// Viewport-scoped file status emblems in `user.sync.status`, read per visible row and never swept.
use crate::backend::listing::Listing;
use crate::backend::meta::{reach, Meta};
use crate::backend::tags;
use flea::ui_logic_plugin_settings::emblems::{parse_xattr, EmblemPair};
use foldhash::{HashMap, HashMapExt};
use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

// The tags and emblems of one row, as its fields.
pub(super) fn append_marks(out: &mut String, path: &Path, dev: u64, tagless: &mut Vec<u64>) {
    if tagless.contains(&dev) {
        return;
    }
    match tags::known_names(path) {
        Ok(names) => write_tags(out, &names),
        // One refusal speaks for the whole filesystem; device 0 is a row whose stat was lost.
        Err(tags::ENOTSUP) if dev != 0 => tagless.push(dev),
        Err(_) => {}
    }
    append_row(out, path, dev, tagless);
}

// Only a tagged row carries tg, its names in stored order and canonical case, the same conditional shape v and l use.
fn write_tags(out: &mut String, names: &[&str]) {
    if !names.is_empty() {
        out.push_str(r#","tg":["#);
        super::write_quoted(out, names);
        out.push(']');
    }
}

// The same fields for the rows a server holds, read together before the window is written; a silent server leaves them empty.
pub(super) fn served(base: &Path, l: &Listing, start: usize, metas: &[Meta]) -> HashMap<usize, String> {
    let mut servers: HashMap<u64, Option<PathBuf>> = HashMap::new();
    let mut away = |m: &Meta| match m.mode != 0 && m.dev != l.base_dev {
        true => servers.entry(m.dev).or_insert_with(|| reach::server_of(m.dev)).clone(),
        false => None,
    };
    let (rows, jobs): (Vec<_>, Vec<_>) = (metas.iter().enumerate())
        .filter_map(|(row, m)| Some((row, (away(m)?, (l.path(base, start + row), m.dev), String::new()))))
        .unzip();
    if jobs.is_empty() {
        return HashMap::new();
    }
    let tagless = Mutex::new(Vec::new());
    let read = reach::read(base, reach::again(l), true, jobs, move |_, (path, dev): &(PathBuf, u64), _| {
        let mut out = String::new();
        let mut refused = tagless.lock().unwrap_or_else(PoisonError::into_inner).clone();
        append_marks(&mut out, path, *dev, &mut refused);
        *tagless.lock().unwrap_or_else(PoisonError::into_inner) = refused;
        out
    }, |(path, _)| path.clone());
    rows.into_iter().zip(read.into_iter().map(Option::unwrap_or_default)).collect()
}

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
