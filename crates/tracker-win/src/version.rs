//! An executable's own name and company, from its version resource: what
//! Task Manager shows ("Google Chrome", "Valve") rather than the file name
//! (docs/adr/0007-app-categorization.md). Read without privilege.

use std::os::windows::ffi::OsStrExt;

use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};

/// The strings Tether uses from a version resource. Each may be missing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionStrings {
    pub description: Option<String>,
    pub product: Option<String>,
    pub company: Option<String>,
}

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Read the version strings of `path`, or `None` when it has no version
/// resource (or cannot be read).
pub fn version_strings(path: &str) -> Option<VersionStrings> {
    let file = wide(path);
    // SAFETY: `file` is NUL-terminated; sizes come from the API, and `data`
    // outlives every pointer VerQueryValueW returns into it.
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(file.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(file.as_ptr()), 0, size, data.as_mut_ptr().cast()).ok()?;

        // The first language/code page the file lists; 0409/04B0 (US English,
        // Unicode) when it lists none.
        let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let translation = wide("\\VarFileInfo\\Translation");
        let (lang, codepage) = if VerQueryValueW(
            data.as_ptr().cast(),
            PCWSTR(translation.as_ptr()),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            && len >= 4
        {
            let pair = std::slice::from_raw_parts(ptr as *const u16, 2);
            (pair[0], pair[1])
        } else {
            (0x0409, 0x04B0)
        };

        let field = |name: &str| -> Option<String> {
            let query = wide(&format!(
                "\\StringFileInfo\\{lang:04x}{codepage:04x}\\{name}"
            ));
            let mut value: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut chars = 0u32;
            if !VerQueryValueW(
                data.as_ptr().cast(),
                PCWSTR(query.as_ptr()),
                &mut value,
                &mut chars,
            )
            .as_bool()
                || chars == 0
            {
                return None;
            }
            let text = std::slice::from_raw_parts(value as *const u16, chars as usize);
            let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
            let s = String::from_utf16_lossy(&text[..end]).trim().to_string();
            (!s.is_empty()).then_some(s)
        };

        Some(VersionStrings {
            description: field("FileDescription"),
            product: field("ProductName"),
            company: field("CompanyName"),
        })
    }
}
