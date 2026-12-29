//! Batched macOS directory enumeration via `getattrlistbulk(2)` with one reusable 64 KiB buffer.
//! One kernel call returns hundreds of entries with names, types, mtimes, Finder hidden flags, and
//! file sizes — zero per-file `stat` syscalls on APFS/HFS+, falling back to `dirfd_enum` if unsupported.
use super::dirfd_enum;
use crate::native::platform::{DirEntry, EntryKind};
use std::ffi::{CStr, CString, OsStr};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const BUFFER_WORDS: usize = 64 * 1024 / 8;
/// Darwin `<sys/vnode.h>` `vtype` values.
const VDIR: u32 = 2;
const VLNK: u32 = 5;

#[derive(Default)]
pub struct Buffer {
    records: Vec<u64>,
}

struct Fd(libc::c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe { libc::close(self.0) };
        }
    }
}

pub fn read_dir(
    dir: &Path,
    buffer: &mut Buffer,
    mut visit: impl FnMut(DirEntry<'_>) -> bool,
) -> io::Result<()> {
    let c_dir = CString::new(dir.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
    let raw = unsafe {
        libc::open(
            c_dir.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = Fd(raw);
    buffer.records.resize(BUFFER_WORDS, 0);
    let mut list = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_RETURNED_ATTRS
            | libc::ATTR_CMN_NAME
            | libc::ATTR_CMN_OBJTYPE
            | libc::ATTR_CMN_MODTIME
            | libc::ATTR_CMN_FLAGS,
        volattr: 0,
        dirattr: 0,
        fileattr: libc::ATTR_FILE_DATALENGTH,
        forkattr: 0,
    };
    let mut answered = false;
    loop {
        let count = unsafe {
            libc::getattrlistbulk(
                fd.0,
                (&raw mut list).cast(),
                buffer.records.as_mut_ptr().cast(),
                buffer.records.len() * 8,
                0,
            )
        };
        if count == 0 {
            return Ok(());
        }
        if count < 0 {
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::ENOTSUP | libc::EOPNOTSUPP | libc::EINVAL) if !answered => {
                    drop(fd);
                    dirfd_enum::read_dir(dir, visit)
                }
                _ => Err(error),
            };
        }
        answered = true;
        if !parse_batch(fd.0, buffer, count as usize, &mut visit) {
            return Ok(());
        }
    }
}

fn parse_batch(
    dir_fd: libc::c_int,
    buffer: &Buffer,
    count: usize,
    visit: &mut impl FnMut(DirEntry<'_>) -> bool,
) -> bool {
    let bytes = unsafe {
        std::slice::from_raw_parts(
            buffer.records.as_ptr().cast::<u8>(),
            buffer.records.len() * 8,
        )
    };
    let mut at = 0usize;
    for _ in 0..count {
        if at + 4 > bytes.len() {
            break;
        }
        let rec_len =
            unsafe { std::ptr::read_unaligned(bytes.as_ptr().add(at).cast::<u32>()) } as usize;
        if rec_len < 4 + std::mem::size_of::<libc::attribute_set_t>() || at + rec_len > bytes.len()
        {
            break;
        }
        let rec_end = at + rec_len;
        let mut cursor = at + 4;
        let returned: libc::attribute_set_t =
            unsafe { std::ptr::read_unaligned(bytes.as_ptr().add(cursor).cast()) };
        cursor += std::mem::size_of::<libc::attribute_set_t>();

        let mut name_bytes: Option<&[u8]> = None;
        let mut name_cstr: Option<&CStr> = None;
        if returned.commonattr & libc::ATTR_CMN_NAME != 0 {
            let ref_size = std::mem::size_of::<libc::attrreference_t>();
            if cursor + ref_size <= rec_end {
                let name_ref: libc::attrreference_t =
                    unsafe { std::ptr::read_unaligned(bytes.as_ptr().add(cursor).cast()) };
                let name_start = cursor.checked_add_signed(name_ref.attr_dataoffset as isize);
                let name_len = name_ref.attr_length as usize;
                if let Some(start) = name_start
                    && start + name_len <= rec_end
                    && name_len > 0
                {
                    let slice = &bytes[start..start + name_len];
                    if let Ok(cstr) = CStr::from_bytes_until_nul(slice) {
                        name_bytes = Some(cstr.to_bytes());
                        name_cstr = Some(cstr);
                    }
                }
                cursor += ref_size;
            }
        }

        let mut objtype = 0u32;
        if returned.commonattr & libc::ATTR_CMN_OBJTYPE != 0 && cursor + 4 <= rec_end {
            objtype = unsafe { std::ptr::read_unaligned(bytes.as_ptr().add(cursor).cast::<u32>()) };
            cursor += 4;
        }

        let mut mtime = 0i64;
        if returned.commonattr & libc::ATTR_CMN_MODTIME != 0 {
            let ts_size = std::mem::size_of::<libc::timespec>();
            if cursor + ts_size <= rec_end {
                let ts: libc::timespec =
                    unsafe { std::ptr::read_unaligned(bytes.as_ptr().add(cursor).cast()) };
                mtime = ts.tv_sec as i64;
                cursor += ts_size;
            }
        }

        let mut flags = 0u32;
        if returned.commonattr & libc::ATTR_CMN_FLAGS != 0 && cursor + 4 <= rec_end {
            flags = unsafe { std::ptr::read_unaligned(bytes.as_ptr().add(cursor).cast::<u32>()) };
            cursor += 4;
        }

        let mut size = 0u64;
        if returned.fileattr & libc::ATTR_FILE_DATALENGTH != 0 && cursor + 8 <= rec_end {
            let raw_size =
                unsafe { std::ptr::read_unaligned(bytes.as_ptr().add(cursor).cast::<i64>()) };
            size = raw_size.max(0) as u64;
        }

        if let (Some(raw_name), Some(cstr)) = (name_bytes, name_cstr)
            && !matches!(raw_name, b"." | b"..")
        {
            let kind = match objtype {
                VDIR => EntryKind::Dir,
                VLNK => {
                    let mut target: libc::stat = unsafe { std::mem::zeroed() };
                    if unsafe { libc::fstatat(dir_fd, cstr.as_ptr(), &mut target, 0) } == 0
                        && (target.st_mode & libc::S_IFMT) == libc::S_IFDIR
                    {
                        EntryKind::DirLink
                    } else {
                        EntryKind::FileLink
                    }
                }
                _ => EntryKind::File,
            };
            let hidden = raw_name.starts_with(b".") || (flags & libc::UF_HIDDEN) != 0;
            let entry = DirEntry {
                name: OsStr::from_bytes(raw_name),
                utf8: std::str::from_utf8(raw_name).ok(),
                kind,
                hidden,
                size,
                mtime,
            };
            if !visit(entry) {
                return false;
            }
        }
        at = rec_end;
    }
    true
}
