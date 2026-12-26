// Viewport-scoped file status emblems in `user.sync.status`, read per visible row and never swept.
use flea::ui_logic_plugin_settings::emblems::{parse_xattr, EmblemPair};
use std::ffi::{CStr, CString};
use std::path::Path;

/// Read `user.sync.status` for one row and append its `"em"` JSON field when present, recording
/// `ENOTSUP` devices in `tagless` so subsequent rows on that mount skip the xattr syscall.
pub(super) fn append_row(out: &mut String, path: &Path, dev: u64, tagless: &mut Vec<u64>) {
    if tagless.contains(&dev) {
        return;
    }
    match read_pair(path) {
        Ok(pair) => write_emblems(out, pair),
        Err(ENOTSUP) if dev != 0 => tagless.push(dev),
        Err(_) => {}
    }
}

fn write_emblems(out: &mut String, pair: EmblemPair) {
    let mut words = [""; 2];
    let mut len = 0;
    for emblem in pair.into_iter().flatten() {
        words[len] = emblem.word();
        len += 1;
    }
    if len > 0 {
        out.push_str(r#","em":["#);
        for (at, word) in words[..len].iter().enumerate() {
            out.push_str(if at == 0 { "\"" } else { ",\"" });
            out.push_str(word);
            out.push('"');
        }
        out.push(']');
    }
}

#[cfg(test)]
const ATTR_NAME: &str = "user.sync.status";
const ATTR: &CStr = c"user.sync.status";
pub(super) const ENOTSUP: i32 = 95;
const ENODATA: i32 = 61;
const ERANGE: i32 = 34;
const STACK_VALUE: usize = 128;
const STACK_PATH: usize = 512;
const MAX_VALUE: usize = 1024;

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn get(path: &CStr, value: &mut [u8]) -> Result<usize, i32> {
    // SAFETY: both names are NUL-terminated and the kernel writes at most value.len() bytes.
    let size = unsafe {
        libc::lgetxattr(
            path.as_ptr(),
            ATTR.as_ptr(),
            value.as_mut_ptr().cast(),
            value.len(),
        )
    };
    usize::try_from(size).map_err(|_| errno())
}

// Read `user.sync.status` on one path without following symlinks; returns ENOTSUP when the FS refuses xattrs.
pub fn read_pair(path: &Path) -> Result<EmblemPair, i32> {
    let bytes = path.as_os_str().as_encoded_bytes();
    let mut stack = [0u8; STACK_PATH];
    let owned;
    let cpath = match stack.get_mut(..=bytes.len()) {
        Some(held) => {
            held[..bytes.len()].copy_from_slice(bytes);
            CStr::from_bytes_with_nul(held).map_err(|_| libc::EINVAL)?
        }
        None => {
            owned = CString::new(bytes).map_err(|_| libc::EINVAL)?;
            owned.as_c_str()
        }
    };
    let mut value = [0u8; STACK_VALUE];
    match get(cpath, &mut value) {
        Ok(size) => Ok(parse_xattr(&value[..size])),
        Err(ENODATA) => Ok([None, None]),
        Err(ERANGE) => {
            let size = match get(cpath, &mut []) {
                Ok(0) => return Ok([None, None]),
                Ok(size) if size > MAX_VALUE => return Ok([None, None]),
                Ok(size) => size,
                Err(ENODATA) => return Ok([None, None]),
                Err(code) => return Err(code),
            };
            let mut buf = vec![0u8; size];
            let got = get(cpath, &mut buf)?.min(buf.len());
            Ok(parse_xattr(&buf[..got]))
        }
        Err(code) => Err(code),
    }
}

#[cfg(test)]
#[path = "sync_emblems_tests.rs"]
mod tests;
