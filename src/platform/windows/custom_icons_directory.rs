//! Native Windows custom folder icon reader/writer via `desktop.ini` (`[.ShellClassInfo]`).
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_SYSTEM, INVALID_FILE_ATTRIBUTES,
};

fn to_wide(p: &Path) -> Vec<u16> {
    OsStr::new(p).encode_wide().chain(Some(0)).collect()
}

pub fn can_edit_directory(path: &Path) -> bool {
    path.is_dir()
}

pub fn folder_icon(path: &Path) -> Option<String> {
    let ini = path.join("desktop.ini");
    let text = fs::read_to_string(&ini).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(rest) = lower
            .strip_prefix("iconresource=")
            .or_else(|| lower.strip_prefix("iconfile="))
        {
            let offset = trimmed.len() - rest.len();
            let raw = trimmed[offset..].trim();
            let cleaned = raw.split(',').next().unwrap_or(raw).trim();
            if !cleaned.is_empty() {
                return Some(cleaned.to_string());
            }
        }
    }
    None
}

pub fn probe_folder_icon(path: &Path) -> Option<Option<String>> {
    if !path.is_dir() {
        return None;
    }
    Some(folder_icon(path))
}

pub(crate) fn edit(path: &Path, value: Option<&str>) -> io::Result<()> {
    let ini = path.join("desktop.ini");
    let ini_w = to_wide(&ini);
    let dir_w = to_wide(path);

    match value.map(str::trim).filter(|s| !s.is_empty()) {
        Some(icon) => {
            if ini.exists() {
                unsafe {
                    SetFileAttributesW(ini_w.as_ptr(), 0);
                }
            }
            let content = format!("[.ShellClassInfo]\r\nIconResource={icon},0\r\n");
            fs::write(&ini, content)?;
            unsafe {
                SetFileAttributesW(ini_w.as_ptr(), FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM);
                let cur = GetFileAttributesW(dir_w.as_ptr());
                if cur != INVALID_FILE_ATTRIBUTES {
                    SetFileAttributesW(dir_w.as_ptr(), cur | FILE_ATTRIBUTE_READONLY);
                }
            }
        }
        None => {
            if ini.exists() {
                unsafe {
                    SetFileAttributesW(ini_w.as_ptr(), 0);
                }
                let _ = fs::remove_file(&ini);
            }
            unsafe {
                let cur = GetFileAttributesW(dir_w.as_ptr());
                if cur != INVALID_FILE_ATTRIBUTES {
                    SetFileAttributesW(dir_w.as_ptr(), cur & !FILE_ATTRIBUTE_READONLY);
                }
            }
        }
    }
    Ok(())
}
