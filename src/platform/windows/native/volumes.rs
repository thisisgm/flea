//! Drives: which letters are mounted, how full they are and what they are formatted as.
use super::paths::{from_wide, wide, with_long};
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetLogicalDrives, GetVolumeInformationW,
};

pub fn letters() -> impl Iterator<Item = char> {
    let mounted = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(move |at| mounted & (1 << at) != 0)
        .map(|at| char::from(b'A' + at))
}

pub fn free_bytes(dir: &Path) -> u64 {
    let mut free = 0u64;
    let (total, whole) = (std::ptr::null_mut(), std::ptr::null_mut());
    if with_long(dir, |wide| unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, total, whole)
    }) != 0
    {
        free
    } else {
        0
    }
}

/// `C:\` or `\\server\share\`.
fn root(path: &Path) -> Option<std::ffi::OsString> {
    match path.components().next()? {
        Component::Prefix(prefix) => {
            let mut root = prefix.as_os_str().to_os_string();
            root.push("\\");
            Some(root)
        }
        _ => None,
    }
}

pub fn filesystem(dir: &Path) -> String {
    let Some(root) = root(dir) else {
        return String::new();
    };
    let mut name = [0u16; 64];
    let (none, unused) = (std::ptr::null_mut(), std::ptr::null_mut());
    let answered = unsafe {
        GetVolumeInformationW(
            wide(root).as_ptr(),
            none,
            0,
            unused,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            name.as_mut_ptr(),
            name.len() as u32,
        )
    };
    if answered != 0 {
        from_wide(&name)
    } else {
        String::new()
    }
}

/// The drive letter, or a hash of the share: enough to tell whether two paths can be renamed into each other.
pub fn id(path: &Path) -> u64 {
    root(path).map_or(0, |root| {
        root.encode_wide().fold(0, |id: u64, unit| {
            let unit = u8::try_from(unit)
                .map_or(u64::from(unit), |byte| u64::from(byte.to_ascii_uppercase()));
            id.wrapping_mul(1_000_003) ^ unit
        })
    })
}
