//! macOS mounted volumes (`/Volumes`) and `statfs` filesystem name & free-space queries.
use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub fn volumes() -> Vec<String> {
    let mut out = vec!["/".into()];
    if let Ok(entries) = std::fs::read_dir("/Volumes") {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && !path.is_symlink() {
                if let Some(text) = path.to_str() {
                    out.push(text.to_string());
                }
            }
        }
    }
    out
}

pub fn free_bytes(dir: &Path) -> u64 {
    let Ok(c_path) = CString::new(dir.as_os_str().as_bytes()) else {
        return 0;
    };
    let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c_path.as_ptr(), &mut stats) } != 0 {
        return 0;
    }
    stats.f_bavail.saturating_mul(u64::from(stats.f_bsize))
}

pub fn filesystem(dir: &Path) -> String {
    let Ok(c_path) = CString::new(dir.as_os_str().as_bytes()) else {
        return String::new();
    };
    let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c_path.as_ptr(), &mut stats) } != 0 {
        return String::new();
    }
    unsafe { CStr::from_ptr(stats.f_fstypename.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}
