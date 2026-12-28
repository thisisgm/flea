//! The Recycle Bin: sent to through the shell, read straight from its `$I` records.
use super::paths::wide;
use super::{enumerate, volumes};
use crate::native::platform::TrashItem;
use crate::native::platform::{EntryKind, Platform};
use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::UI::Shell::{
    SHEmptyRecycleBinW, SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI,
    FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
    SHERB_NOSOUND, SHFILEOPSTRUCTW,
};

const DRIVE_FIXED: u32 = 3;
const E_UNEXPECTED: i32 = 0x8000_FFFF_u32 as i32;

pub fn send(paths: &[PathBuf]) -> io::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    // One double-ended list and one call. The shell takes only plain absolute paths here.
    let mut from: Vec<u16> = paths
        .iter()
        .flat_map(|path| path.as_os_str().encode_wide().chain([0]))
        .collect();
    from.push(0);
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    // Asks nothing, except before an item the bin has no room for would be gone for good.
    op.fFlags =
        (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_SILENT | FOF_NOERRORUI)
            as u16;
    match unsafe { SHFileOperationW(&mut op) } {
        0 if op.fAnyOperationsAborted == 0 => Ok(()),
        0 => Err(io::Error::other(
            "some items were not moved to the Recycle Bin",
        )),
        code => Err(io::Error::other(format!(
            "the Recycle Bin refused the items (code {code:#x})"
        ))),
    }
}

pub fn empty() -> io::Result<()> {
    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    match unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), flags) } {
        // An already empty bin answers this.
        0 | E_UNEXPECTED => Ok(()),
        code => Err(io::Error::other(format!(
            "the Recycle Bin was not emptied (code {code:#x})"
        ))),
    }
}

/// Size, deletion time and original path from a `$I` record: version 1 up to Windows 8, 2 since.
fn parse(record: &[u8]) -> Option<(u64, i64, PathBuf)> {
    let word = |at: usize| Some(u64::from_le_bytes(record.get(at..at + 8)?.try_into().ok()?));
    let text = match word(0)? {
        1 => record.get(24..)?,
        2 => {
            let units = u32::from_le_bytes(record.get(24..28)?.try_into().ok()?) as usize;
            let text = record.get(28..)?;
            &text[..text.len().min(units.saturating_mul(2))]
        }
        _ => return None,
    };
    let units = text
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
    let path: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
    (!path.is_empty()).then_some(())?;
    Some((
        word(8)?,
        enumerate::unix_time(word(16)?),
        PathBuf::from(OsString::from_wide(&path)),
    ))
}

fn read_entry(info: &Path, data: PathBuf, directory: bool) -> Option<TrashItem> {
    let (size, deleted_unix, original) = parse(&std::fs::read(info).ok()?)?;
    Some(TrashItem {
        original,
        data,
        info: Some(info.to_path_buf()),
        size,
        deleted_unix,
        directory,
    })
}

pub fn items() -> Vec<TrashItem> {
    let mut buffer = enumerate::Buffer::default();
    let mut pairs: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
    for letter in volumes::letters() {
        let root = format!("{letter}:\\");
        if unsafe { GetDriveTypeW(wide(&root).as_ptr()) } != DRIVE_FIXED {
            continue;
        }
        let bin = Path::new(&root).join("$Recycle.Bin");
        let mut users = Vec::new();
        let _ = super::Windows::read_dir(&bin, &mut buffer, |entry| {
            if entry.kind == EntryKind::Dir {
                users.push(bin.join(entry.name));
            }
            true
        });
        // Another user's bin refuses the read and is skipped.
        for user in users {
            // Collect both `$I*` metadata and `$R*` data kinds in one pass, avoiding per-item GetFileAttributesW.
            let mut infos: Vec<(String, PathBuf)> = Vec::new();
            let mut data_kinds: HashMap<String, (PathBuf, bool)> = HashMap::new();
            let _ = super::Windows::read_dir(&user, &mut buffer, |entry| {
                let Some(name) = entry.name.to_str() else {
                    return true;
                };
                if let Some(suffix) = name.strip_prefix("$I") {
                    infos.push((suffix.to_ascii_lowercase(), user.join(entry.name)));
                } else if let Some(suffix) = name.strip_prefix("$R") {
                    data_kinds.insert(
                        suffix.to_ascii_lowercase(),
                        (user.join(entry.name), entry.kind.is_dir()),
                    );
                }
                true
            });
            for (suffix, info_path) in infos {
                if let Some((data_path, is_dir)) = data_kinds.remove(&suffix) {
                    pairs.push((info_path, data_path, is_dir));
                }
            }
        }
    }
    let items = Mutex::new(Vec::with_capacity(pairs.len()));
    crate::native::platform::each(&pairs, |(info, data, is_dir)| {
        if let Some(item) = read_entry(info, data.clone(), *is_dir) {
            items
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(item);
        }
    });
    items.into_inner().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[test]
fn records_of_both_versions_parse() {
    let path: Vec<u8> = "C:\\a b.txt\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let head = |version: u64| {
        [version, 42, 133_000_000_000_000_000]
            .map(u64::to_le_bytes)
            .concat()
    };
    let new = [head(2), 11u32.to_le_bytes().to_vec(), path.clone()].concat();
    let old = [head(1), path].concat();
    for record in [&new, &old] {
        let (size, _, original) = parse(record).unwrap();
        assert_eq!((size, original.as_path()), (42, Path::new(r"C:\a b.txt")));
    }
    assert!(parse(&new[..20]).is_none());
    assert!(parse(&[]).is_none());
}
