//! Finding and closing a blocked app's processes on Windows.
//!
//! Blocking itself is not done here: the session helper covers a blocked app
//! with the block screen (an always-on-top window), so the app keeps running
//! and nothing is lost. This controller is used only when the person chooses
//! Close on the block screen, as the agent-side fallback for `CloseApps`.

use std::mem::size_of;

use st_core::hosted;
use st_core::model::AppKey;
use st_core::platform::{PlatformError, PlatformResult, ProcessController};
use st_win32::{
    app_user_model_id, image_path_from_handle, open_process_query, process_command_line,
    wide_to_string,
};

use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

#[derive(Default)]
pub struct Win32ProcessController;

impl Win32ProcessController {
    pub fn new() -> Self {
        Self
    }
}

/// Every live PID running as the packaged app `aumid` (a Store app). Each
/// process is asked for its own ID, so this needs one handle per process;
/// it runs only when someone chooses Close.
fn packaged_processes(aumid: &str) -> PlatformResult<Vec<u32>> {
    let mut pids = Vec::new();
    for pid in all_pids()? {
        let Ok(handle) = open_process_query(pid) else {
            continue;
        };
        if app_user_model_id(&handle).is_some_and(|id| id.eq_ignore_ascii_case(aumid)) {
            pids.push(pid);
        }
    }
    Ok(pids)
}

/// Every live PID of a generic host (`javaw.exe`, `python.exe`) running
/// `target`, decided by `st_core::hosted` exactly as the tracker keyed it.
fn hosted_processes(target: &str) -> PlatformResult<Vec<u32>> {
    let mut pids = Vec::new();
    for pid in all_pids()? {
        let Ok(handle) = open_process_query(pid) else {
            continue;
        };
        let Ok(path) = image_path_from_handle(&handle) else {
            continue;
        };
        let host = AppKey::windows_exe(&path);
        if !hosted::is_host(host.basename()) {
            continue;
        }
        let running = process_command_line(&handle)
            .and_then(|line| hosted::hosted_target(host.basename(), &line))
            .map(|t| AppKey::windows_exe(&t));
        if matches!(running, Some(AppKey::WindowsExe(t)) if t == target) {
            pids.push(pid);
        }
    }
    Ok(pids)
}

/// Every live PID, from a ToolHelp snapshot.
fn all_pids() -> PlatformResult<Vec<u32>> {
    // SAFETY: the snapshot handle is closed on all paths, and PROCESSENTRY32W
    // has its dwSize set before the first call as the API requires.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
            .map_err(|e| PlatformError::Other(format!("CreateToolhelp32Snapshot: {e}")))?;
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(PlatformError::Other("invalid process snapshot".into()));
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut pids = Vec::new();
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                pids.push(entry.th32ProcessID);
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        Ok(pids)
    }
}

impl ProcessController for Win32ProcessController {
    /// Every live PID whose image path matches `key`.
    ///
    /// Returns the whole set rather than one PID because browsers and Electron
    /// apps are process trees; closing only the parent leaves the renderers
    /// running and the window responsive.
    fn find_processes(&mut self, key: &AppKey) -> PlatformResult<Vec<u32>> {
        let target_path = match key {
            AppKey::WindowsExe(path) => path,
            AppKey::WindowsAumid(aumid) => return packaged_processes(aumid),
            _ => {
                return Err(PlatformError::Unsupported(
                    "process lookup for non-Windows app keys",
                ))
            }
        };
        if !target_path.ends_with(".exe") {
            // A jar, script or game folder run by a generic host.
            return hosted_processes(target_path);
        }
        let target_basename = key.basename().to_string();

        // SAFETY: the snapshot handle is closed on all paths, and PROCESSENTRY32W
        // has its dwSize set before the first call as the API requires.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
                .map_err(|e| PlatformError::Other(format!("CreateToolhelp32Snapshot: {e}")))?;
            if snapshot == INVALID_HANDLE_VALUE {
                return Err(PlatformError::Other("invalid process snapshot".into()));
            }

            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };

            let mut pids = Vec::new();
            if Process32FirstW(snapshot, &mut entry).is_ok() {
                loop {
                    let name = wide_to_string(&entry.szExeFile).to_lowercase();
                    // Cheap name filter first; the full-path check needs a
                    // handle per process, which is far more expensive.
                    if name == target_basename {
                        // Image-path querying is delegated to st_win32, the
                        // workspace's canonical Win32 plumbing: this crate used
                        // to carry a private OpenProcess +
                        // QueryFullProcessImageNameW + UTF-16-decode copy that
                        // would drift exactly as that crate's docs warn.
                        if let Ok(handle) = open_process_query(entry.th32ProcessID) {
                            if let Ok(path) = image_path_from_handle(&handle) {
                                let norm = path.replace('/', "\\").to_lowercase();
                                if norm == *target_path
                                    || norm.ends_with(&format!("\\{target_basename}"))
                                {
                                    pids.push(entry.th32ProcessID);
                                }
                            }
                        }
                    }
                    if Process32NextW(snapshot, &mut entry).is_err() {
                        break;
                    }
                }
            }

            let _ = CloseHandle(snapshot);
            Ok(pids)
        }
    }

    /// Ends one process. Called only for an app the person chose to close.
    fn terminate(&mut self, pid: u32) -> PlatformResult<()> {
        // SAFETY: handle opened and closed locally.
        unsafe {
            let handle = OpenProcess(PROCESS_TERMINATE, false, pid)
                .map_err(|_| PlatformError::ProcessGone(pid))?;
            let result = TerminateProcess(handle, 1);
            let _ = CloseHandle(handle);
            result.map_err(|e| PlatformError::Other(format!("TerminateProcess({pid}): {e}")))
        }
    }

    fn backend(&self) -> &'static str {
        "win32-overlay"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_to_string_stops_at_the_nul() {
        // Now exercised through the adopted st_win32 re-export; the private
        // copy this crate used to own is gone.
        let mut buf = [0u16; 8];
        for (i, c) in "abc".encode_utf16().enumerate() {
            buf[i] = c;
        }
        assert_eq!(wide_to_string(&buf), "abc");
    }

    #[test]
    fn a_packaged_app_that_is_not_running_has_no_processes() {
        let mut c = Win32ProcessController::new();
        let key = AppKey::WindowsAumid("Tether.NotInstalled_0000000000000!App".into());
        assert_eq!(c.find_processes(&key).expect("lookup"), Vec::<u32>::new());
    }

    #[test]
    fn non_windows_keys_are_reported_as_unsupported() {
        let mut c = Win32ProcessController::new();
        let key = AppKey::LinuxDesktop("org.mozilla.firefox".into());
        assert!(matches!(
            c.find_processes(&key),
            Err(PlatformError::Unsupported(_))
        ));
    }
}
