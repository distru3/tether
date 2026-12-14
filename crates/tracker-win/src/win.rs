//! Win32 foreground-window and idle detection.
//!
//! Media playback counts as presence: input-idle time is ignored while an
//! audio session is active (see `Win32IdleMonitor`), so watching a film is not
//! scored as idle.
//!
//! Store apps whose window belongs to `ApplicationFrameHost.exe` are keyed by
//! the hosted app's Application User Model ID ([`AppKey::WindowsAumid`]):
//! the host's child window owned by another process is the app itself.
//! A generic host (`javaw.exe`, `python.exe`) is keyed by the jar, script or
//! game folder on its command line, and a launcher's helper
//! (`steamwebhelper.exe`) by the program that started it (`st_core::hosted`).
//!
//! # Known gaps
//!
//! * **A Store app that is starting or suspended** has no hosted child window
//!   yet, so for that moment it reports as `ApplicationFrameHost.exe`.
//! * **Session lock.** Detected only indirectly here (the foreground window
//!   becomes `LogonUI.exe` or nothing). The real fix is subscribing to
//!   `WTSRegisterSessionNotification` in the session helper and pushing an
//!   explicit lock event.

use std::collections::HashMap;
use std::mem::size_of;

use st_core::classify::pick_display_name;
use st_core::hosted;
use st_core::model::AppKey;
use st_core::platform::{
    ActiveWindow, IdleMonitor, IdleState, PlatformError, PlatformResult, WindowTracker,
};

use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE, HWND, LPARAM};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
};

use crate::version::version_strings;

/// Processes that are never the "app the user is using", even when they own the
/// foreground window.
const SHELL_PROCESSES: &[&str] = &[
    // The desktop and taskbar. Focus lands here between apps and while the
    // Start menu is open; crediting it would invent hours of phantom usage.
    "explorer.exe",
    // Lock screen and credential UI.
    "logonui.exe",
    "lockapp.exe",
    // Alt-Tab / task switcher and other shell surfaces.
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
];

pub struct Win32WindowTracker {
    capture_titles: bool,
    /// Name and publisher per executable path, read once from its version
    /// resource.
    names: HashMap<String, (String, Option<String>)>,
    /// What a generic host (`javaw.exe`, `python.exe`) is running, per pid
    /// and image path: a pid's command line never changes, and the path
    /// guards against a reused pid.
    hosted: HashMap<u32, (String, Option<String>)>,
}

impl Win32WindowTracker {
    /// `capture_titles` should mirror the `capture_window_titles` setting.
    /// Window titles leak document names, page titles and occasionally
    /// credentials, so this defaults to off in the database.
    pub fn new(capture_titles: bool) -> Self {
        Self {
            capture_titles,
            names: HashMap::new(),
            hosted: HashMap::new(),
        }
    }

    /// The jar, script or game folder a generic host is running
    /// ([`hosted::hosted_target`]), or `None` to keep the host's own key.
    fn hosted_target(&mut self, pid: u32, path: &str, basename: &str) -> Option<String> {
        if let Some((seen_path, target)) = self.hosted.get(&pid) {
            if seen_path == path {
                return target.clone();
            }
        }
        let target = st_win32::open_process_query(pid)
            .ok()
            .and_then(|h| st_win32::process_command_line(&h))
            .and_then(|line| hosted::hosted_target(basename, &line));
        if self.hosted.len() >= 1024 {
            self.hosted.clear();
        }
        self.hosted.insert(pid, (path.to_string(), target.clone()));
        target
    }

    /// The app's own name and company (what Task Manager shows), falling
    /// back to the file name.
    fn name_and_publisher(&mut self, path: &str) -> (String, Option<String>) {
        if let Some(found) = self.names.get(path) {
            return found.clone();
        }
        let strings = version_strings(path).unwrap_or_default();
        let found = (
            pick_display_name(
                strings.description.as_deref(),
                strings.product.as_deref(),
                path,
            ),
            strings.company,
        );
        // A session sees a few hundred executables at most; the cap only
        // guards against a pathological stream of one-off paths.
        if self.names.len() >= 4096 {
            self.names.clear();
        }
        self.names.insert(path.to_string(), found.clone());
        found
    }
}

impl WindowTracker for Win32WindowTracker {
    fn active_window(&mut self) -> PlatformResult<Option<ActiveWindow>> {
        // SAFETY: every call below is a plain Win32 query. The handle from
        // OpenProcess is closed on all paths, and the wide-string buffer is
        // sized from MAX_PATH-style bounds before being read back.
        unsafe {
            let hwnd: HWND = GetForegroundWindow();
            if hwnd.0.is_null() {
                // No focused window: locked, on the desktop, or the compositor
                // is mid-restart. Normal, not an error.
                return Ok(None);
            }

            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 {
                return Ok(None);
            }

            let mut path = process_image_path(pid)?;
            let mut key = AppKey::windows_exe(&path);
            if key.basename() == FRAME_HOST {
                if let Some((app_pid, app_path, aumid)) = hosted_app(hwnd, pid) {
                    pid = app_pid;
                    path = app_path;
                    key = AppKey::WindowsAumid(aumid);
                }
            }
            if hosted::folds_into_parent(key.basename()) {
                if let Some((owner_pid, owner_path)) = owning_process(pid) {
                    pid = owner_pid;
                    path = owner_path;
                    key = AppKey::windows_exe(&path);
                }
            }
            let mut hosted_name = None;
            if hosted::is_host(key.basename()) {
                let basename = key.basename().to_string();
                if let Some(target) = self.hosted_target(pid, &path, &basename) {
                    hosted_name = Some(hosted::display_name(&target));
                    key = AppKey::windows_exe(&target);
                }
            }

            if SHELL_PROCESSES.contains(&key.basename()) {
                return Ok(None);
            }

            let title = if self.capture_titles {
                window_title(hwnd)
            } else {
                None
            };

            let (display_name, publisher) = match hosted_name {
                // The host's version info names Java or Python, not the app.
                Some(name) => (name, None),
                None => self.name_and_publisher(&path),
            };
            Ok(Some(ActiveWindow {
                display_name,
                publisher,
                key,
                pid,
                title,
            }))
        }
    }

    fn backend(&self) -> &'static str {
        "win32"
    }
}

/// Full image path of a process, via `QueryFullProcessImageNameW`.
///
/// `PROCESS_QUERY_LIMITED_INFORMATION` is used rather than the broader
/// `PROCESS_QUERY_INFORMATION` because it succeeds against elevated and
/// protected processes without needing debug privilege.
unsafe fn process_image_path(pid: u32) -> PlatformResult<String> {
    let handle: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
        .map_err(|_| PlatformError::ProcessGone(pid))?;

    // Long paths can exceed MAX_PATH; 32k wide chars is the documented ceiling.
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    let result = QueryFullProcessImageNameW(
        handle,
        PROCESS_NAME_WIN32,
        PWSTR(buf.as_mut_ptr()),
        &mut len,
    );
    let _ = CloseHandle(handle);

    result.map_err(|e| {
        PlatformError::Other(format!(
            "QueryFullProcessImageNameW failed for pid {pid}: {e}"
        ))
    })?;

    buf.truncate(len as usize);
    Ok(String::from_utf16_lossy(&buf))
}

/// The first ancestor of a helper process (`steamwebhelper.exe`) that is
/// not itself a helper: the program the time belongs to.
fn owning_process(pid: u32) -> Option<(u32, String)> {
    let mut current = pid;
    // Helpers start helpers; a few levels is plenty and bounds a loop.
    for _ in 0..4 {
        let handle = st_win32::open_process_query(current).ok()?;
        let parent = st_win32::parent_pid(&handle)?;
        let parent_path = st_win32::process_image_path(parent).ok()?;
        if !hosted::folds_into_parent(AppKey::windows_exe(&parent_path).basename()) {
            return Some((parent, parent_path));
        }
        current = parent;
    }
    None
}

/// The process that draws every Store (UWP) app's window frame.
const FRAME_HOST: &str = "applicationframehost.exe";

/// The Store app inside an `ApplicationFrameHost` window: the child window
/// owned by a process other than the host. Returns its pid, image path and
/// Application User Model ID.
unsafe fn hosted_app(frame: HWND, host_pid: u32) -> Option<(u32, String, String)> {
    struct Search {
        host_pid: u32,
        found: u32,
    }
    unsafe extern "system" fn visit(child: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: lparam is the `Search` below, alive for the whole
        // EnumChildWindows call.
        let search = &mut *(lparam.0 as *mut Search);
        let mut pid = 0u32;
        GetWindowThreadProcessId(child, Some(&mut pid));
        if pid != 0 && pid != search.host_pid {
            search.found = pid;
            return BOOL(0); // stop
        }
        BOOL(1)
    }
    let mut search = Search { host_pid, found: 0 };
    let _ = EnumChildWindows(
        frame,
        Some(visit),
        LPARAM(&mut search as *mut Search as isize),
    );
    if search.found == 0 {
        return None;
    }
    let handle = st_win32::open_process_query(search.found).ok()?;
    let aumid = st_win32::app_user_model_id(&handle)?;
    let path = st_win32::image_path_from_handle(&handle).ok()?;
    Some((search.found, path, aumid))
}

unsafe fn window_title(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 512];
    let len = GetWindowTextW(hwnd, &mut buf);
    if len <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

pub struct Win32IdleMonitor {
    threshold_secs: u64,
}

impl Win32IdleMonitor {
    pub fn new(threshold_secs: u64) -> Self {
        Self { threshold_secs }
    }
}

impl IdleMonitor for Win32IdleMonitor {
    fn idle_state(&mut self) -> PlatformResult<IdleState> {
        // SAFETY: GetLastInputInfo writes into a correctly sized struct;
        // GetTickCount has no preconditions.
        unsafe {
            let mut info = LASTINPUTINFO {
                cbSize: size_of::<LASTINPUTINFO>() as u32,
                dwTime: 0,
            };
            if !GetLastInputInfo(&mut info).as_bool() {
                return Err(PlatformError::Other("GetLastInputInfo failed".into()));
            }

            // GetTickCount wraps every ~49.7 days, so subtract with wrapping.
            let idle_ms = GetTickCount().wrapping_sub(info.dwTime);
            let idle_secs = u64::from(idle_ms) / 1000;

            Ok(if idle_secs >= self.threshold_secs {
                if is_media_playing() {
                    IdleState::Active
                } else {
                    IdleState::Idle {
                        for_secs: idle_secs,
                    }
                }
            } else {
                IdleState::Active
            })
        }
    }

    fn backend(&self) -> &'static str {
        "win32-lastinput"
    }
}

/// Checks if video or audio is currently playing.
/// Returns true if the system display is required (video playback)
/// or if any audio session is active (audio playback).
fn is_media_playing() -> bool {
    unsafe {
        // Check if display is kept awake (Video)
        let mut state: u32 = 0;
        let res = windows::Win32::System::Power::CallNtPowerInformation(
            windows::Win32::System::Power::SystemExecutionState,
            None,
            0,
            Some(&mut state as *mut u32 as *mut std::ffi::c_void),
            4,
        );
        if res == windows::Win32::Foundation::STATUS_SUCCESS
            && (state & windows::Win32::System::Power::ES_DISPLAY_REQUIRED.0) != 0
        {
            return true;
        }

        // Check if audio is playing
        use windows::Win32::Media::Audio::{
            eConsole, eRender, AudioSessionStateActive, IAudioSessionManager2, IMMDeviceEnumerator,
            MMDeviceEnumerator,
        };
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

        let Ok(enumerator) = windows::Win32::System::Com::CoCreateInstance::<_, IMMDeviceEnumerator>(
            &MMDeviceEnumerator,
            None,
            windows::Win32::System::Com::CLSCTX_ALL,
        ) else {
            return false;
        };

        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };

        let Ok(manager) =
            device.Activate::<IAudioSessionManager2>(windows::Win32::System::Com::CLSCTX_ALL, None)
        else {
            return false;
        };

        let Ok(session_enum) = manager.GetSessionEnumerator() else {
            return false;
        };

        let Ok(count) = session_enum.GetCount() else {
            return false;
        };

        for i in 0..count {
            if let Ok(session) = session_enum.GetSession(i) {
                if let Ok(state) = session.GetState() {
                    if state == AudioSessionStateActive {
                        return true;
                    }
                }
            }
        }

        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_processes_are_matched_case_insensitively() {
        // AppKey::windows_exe lower-cases, so the list only needs lower-case
        // entries. This test locks that invariant in.
        let key = AppKey::windows_exe("C:\\Windows\\Explorer.EXE");
        assert!(SHELL_PROCESSES.contains(&key.basename()));
    }

    #[test]
    fn shell_process_list_is_lowercase() {
        for p in SHELL_PROCESSES {
            assert_eq!(*p, p.to_lowercase(), "{p} must be lower-case to match");
        }
    }
}
