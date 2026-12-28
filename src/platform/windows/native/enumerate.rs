//! Directory reads through one handle and one large buffer. Each kernel call fills the buffer with hundreds
//! of entries, attributes and sizes included, so no file is ever opened to list it.
use super::{paths, with_long};
use crate::native::platform::{DirEntry, EntryKind};
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, FILETIME, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileFullDirectoryInfo, FindClose, FindExInfoBasic, FindExSearchNameMatch,
    FindFirstFileExW, FindNextFileW, GetFileInformationByHandleEx, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FULL_DIR_INFO, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FIND_FIRST_EX_LARGE_FETCH, OPEN_EXISTING, WIN32_FIND_DATAW,
};

/// Held in u64s for the records' alignment. 64 KiB is also the most a network share returns at once.
const BUFFER_WORDS: usize = 64 * 1024 / 8;
/// Set on tags that stand for another path: symlinks and junctions, but not OneDrive or deduplicated files.
const NAME_SURROGATE: u32 = 0x2000_0000;

#[derive(Default)]
pub struct Buffer {
    records: Vec<u64>,
    name: Vec<u8>,
}

pub fn unix_time(ticks: u64) -> i64 {
    const EPOCH_SECONDS: i64 = 11_644_473_600;
    (ticks / 10_000_000) as i64 - EPOCH_SECONDS
}

pub fn kind(attributes: u32, tag: u32) -> EntryKind {
    let link = attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && tag & NAME_SURROGATE != 0;
    match (attributes & FILE_ATTRIBUTE_DIRECTORY != 0, link) {
        (true, false) => EntryKind::Dir,
        (true, true) => EntryKind::DirLink,
        (false, false) => EntryKind::File,
        (false, true) => EntryKind::FileLink,
    }
}

/// Decodes into `scratch` without allocating per file. Pure ASCII takes a tight byte loop; non-ASCII
/// decodes UTF-16, and a lone surrogate keeps its exact form so the file can still be opened and deleted.
fn with_name<R>(
    units: &[u16],
    scratch: &mut Vec<u8>,
    run: impl FnOnce(&OsStr, Option<&str>) -> R,
) -> R {
    scratch.clear();
    if units.iter().all(|&unit| unit < 0x80) {
        scratch.reserve(units.len());
        scratch.extend(units.iter().map(|&unit| unit as u8));
        // SAFETY: every byte pushed is `< 0x80`, which is valid UTF-8.
        let text = unsafe { std::str::from_utf8_unchecked(scratch) };
        return run(OsStr::new(text), Some(text));
    }
    let mut encoded = [0u8; 4];
    for unit in char::decode_utf16(units.iter().copied()) {
        match unit {
            Ok(c) => scratch.extend_from_slice(c.encode_utf8(&mut encoded).as_bytes()),
            Err(_) => return run(&OsString::from_wide(units), None),
        }
    }
    // SAFETY: only UTF-8 bytes from `char::encode_utf8` were pushed.
    let text = unsafe { std::str::from_utf8_unchecked(scratch) };
    run(OsStr::new(text), Some(text))
}

fn dots(units: &[u16]) -> bool {
    const DOT: u16 = b'.' as u16;
    matches!(units, [DOT] | [DOT, DOT])
}

fn hidden(units: &[u16], attributes: u32) -> bool {
    units.first() == Some(&u16::from(b'.'))
        || attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
}

pub fn read_dir(
    dir: &Path,
    buffer: &mut Buffer,
    mut visit: impl FnMut(DirEntry<'_>) -> bool,
) -> io::Result<()> {
    let handle = with_long(dir, |wide| unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    });
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    buffer.records.resize(BUFFER_WORDS, 0);
    let mut answered = false;
    loop {
        let read = unsafe {
            GetFileInformationByHandleEx(
                handle.as_raw_handle(),
                FileFullDirectoryInfo,
                buffer.records.as_mut_ptr().cast(),
                (BUFFER_WORDS * 8) as u32,
            )
        };
        if read == 0 {
            let error = io::Error::last_os_error();
            return match error.raw_os_error().map(|code| code as u32) {
                Some(ERROR_NO_MORE_FILES | ERROR_FILE_NOT_FOUND) => Ok(()),
                // A redirector or filter without this query still answers the older one.
                _ if !answered => find_files(dir, buffer, visit),
                _ => Err(error),
            };
        }
        answered = true;
        if !records(buffer, &mut visit) {
            return Ok(());
        }
    }
}

/// Walks one filled buffer; false once `visit` has had enough.
fn records(buffer: &mut Buffer, visit: &mut impl FnMut(DirEntry<'_>) -> bool) -> bool {
    let base = buffer.records.as_ptr().cast::<u8>();
    let mut at = 0usize;
    loop {
        // The kernel aligns every record to eight bytes and its name lies inside the buffer it filled.
        let (record, units) = unsafe {
            let record = base.add(at).cast::<FILE_FULL_DIR_INFO>();
            let name = std::ptr::addr_of!((*record).FileName).cast::<u16>();
            (
                &*record,
                std::slice::from_raw_parts(name, (*record).FileNameLength as usize / 2),
            )
        };
        if !dots(units) {
            // For a reparse point this field holds its tag rather than a size.
            let kind = kind(record.FileAttributes, record.EaSize);
            let hidden = hidden(units, record.FileAttributes);
            let (size, mtime) = (
                record.EndOfFile as u64,
                unix_time(record.LastWriteTime as u64),
            );
            if !with_name(units, &mut buffer.name, |name, utf8| {
                visit(DirEntry {
                    name,
                    utf8,
                    kind,
                    hidden,
                    size,
                    mtime,
                })
            }) {
                return false;
            }
        }
        if record.NextEntryOffset == 0 {
            return true;
        }
        at += record.NextEntryOffset as usize;
    }
}

fn find_files(
    dir: &Path,
    buffer: &mut Buffer,
    mut visit: impl FnMut(DirEntry<'_>) -> bool,
) -> io::Result<()> {
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = with_long(&dir.join("*"), |wide| unsafe {
        FindFirstFileExW(
            wide.as_ptr(),
            FindExInfoBasic,
            (&raw mut data).cast(),
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    });
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    loop {
        let len = data
            .cFileName
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(data.cFileName.len());
        let units = &data.cFileName[..len];
        let FILETIME {
            dwLowDateTime: low,
            dwHighDateTime: high,
        } = data.ftLastWriteTime;
        let entry = |name: &OsStr, utf8: Option<&str>| {
            visit(DirEntry {
                name,
                utf8,
                kind: kind(data.dwFileAttributes, data.dwReserved0),
                hidden: hidden(units, data.dwFileAttributes),
                size: (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow),
                mtime: unix_time((u64::from(high) << 32) | u64::from(low)),
            })
        };
        if !dots(units) && !with_name(units, &mut buffer.name, entry) {
            break;
        }
        if unsafe { FindNextFileW(handle, &mut data) } == 0 {
            break;
        }
    }
    unsafe { FindClose(handle) };
    Ok(())
}

/// What a path itself is, asked of its parent's records so nothing is opened.
pub fn kind_of(path: &Path) -> io::Result<EntryKind> {
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = with_long(path, |wide| unsafe {
        FindFirstFileExW(
            wide.as_ptr(),
            FindExInfoBasic,
            (&raw mut data).cast(),
            FindExSearchNameMatch,
            std::ptr::null(),
            0,
        )
    });
    if handle == INVALID_HANDLE_VALUE {
        // A drive root has no parent to ask.
        let error = io::Error::last_os_error();
        return if path.parent().is_none() && path.is_dir() {
            Ok(EntryKind::Dir)
        } else {
            Err(error)
        };
    }
    unsafe { FindClose(handle) };
    debug_assert!(!paths::from_wide(&data.cFileName).is_empty());
    Ok(kind(data.dwFileAttributes, data.dwReserved0))
}
