// Dolphin-compatible file tags in user.xdg.tags, read per viewport row and never swept.
use crate::error::FleaError;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

// The attribute Dolphin reads and writes; a comma separated list of names.
pub(super) const ATTR: &CStr = c"user.xdg.tags";
// ENOTSUP on Linux; EOPNOTSUPP shares this value, so one constant refuses either spelling.
pub(super) const ENOTSUP: i32 = 95;
// ENODATA: the filesystem answers tags, this file just has none.
const ENODATA: i32 = 61;
// ERANGE: the stored value is longer than the buffer handed over.
const ERANGE: i32 = 34;
// All seven names with separators take 40 bytes, so a longer value is a foreign one.
const STACK_VALUE: usize = 256;
const STACK_PATH: usize = 512;
// A hostile value cannot exceed the filesystem's own limit; this caps the read, never the write.
pub(crate) const MAX_VALUE: usize = 65536;

// Flea's seven names in menu order, which is also the 1 to 7 key order; see ui/js/Tags.js.
pub const NAMES: [&str; 7] = ["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Gray"];

unsafe extern "C" {
    fn lgetxattr(
        path: *const c_char,
        name: *const c_char,
        value: *mut c_void,
        size: usize,
    ) -> isize;
    fn lsetxattr(
        path: *const c_char,
        name: *const c_char,
        value: *const c_void,
        size: usize,
        flags: c_int,
    ) -> c_int;
    fn lremovexattr(path: *const c_char, name: *const c_char) -> c_int;
    fn fsetxattr(
        fd: c_int,
        name: *const c_char,
        value: *const c_void,
        size: usize,
        flags: c_int,
    ) -> c_int;
}

// Sample input: "red" answers Some("Red"), "Custom" answers None.
pub fn known(name: &str) -> Option<&'static str> {
    NAMES
        .iter()
        .find(|known| known.eq_ignore_ascii_case(name))
        .copied()
}

// One stored name answers a lowercased want, so foreign names match in any case.
pub fn name_matches(got: &str, want_lower: &str) -> bool {
    got.to_lowercase() == want_lower
}

// Sample input: b"Red, Custom ,,Blue" answers ["Red", "Custom", "Blue"].
pub fn parse(raw: &[u8]) -> Vec<String> {
    raw.split(|b| *b == b',')
        .map(|part| String::from_utf8_lossy(part).trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

pub fn join(names: &[String]) -> Vec<u8> {
    names.join(",").into_bytes()
}

// A name no caller can produce still refuses here rather than truncating at the syscall.
fn cpath(path: &Path) -> Result<CString, FleaError> {
    CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| unnameable(path))
}

fn unnameable(path: &Path) -> FleaError {
    FleaError {
        where_: "tags".into(),
        path: path.to_string_lossy().into(),
        msg: "the file name cannot be represented".into(),
    }
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn io_err(where_: &str, path: &Path, code: i32) -> FleaError {
    crate::error::from_io(
        where_,
        &path.to_string_lossy(),
        &std::io::Error::from_raw_os_error(code),
    )
}

#[cfg(test)]
thread_local! { pub(crate) static SEARCH_TAG_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

// Why a stored value could not be read: a name no syscall takes, a value past MAX_VALUE, or the kernel's own code.
pub(super) enum Unread {
    Name,
    TooLarge,
    Code(i32),
}

// Hands the stored value to `read`, or answers None for an untagged file. One syscall answers any value that fits the stack.
fn with_value<T>(path: &Path, read: impl FnOnce(&[u8]) -> T) -> Result<Option<T>, Unread> {
    #[cfg(test)]
    SEARCH_TAG_CALLS.with(|calls| calls.set(calls.get() + 1));
    let bytes = path.as_os_str().as_encoded_bytes();
    let mut stack = [0; STACK_PATH];
    let owned;
    let path = match stack.get_mut(..=bytes.len()) {
        Some(held) => {
            held[..bytes.len()].copy_from_slice(bytes);
            CStr::from_bytes_with_nul(held).map_err(|_| Unread::Name)?
        }
        None => {
            owned = CString::new(bytes).map_err(|_| Unread::Name)?;
            owned.as_c_str()
        }
    };
    read_value(|value| get(path, value), read)
}

// `get` stores the value and answers its size, or answers the size alone for an empty buffer.
pub(super) fn read_value<T>(
    mut get: impl FnMut(&mut [u8]) -> Result<usize, i32>,
    read: impl FnOnce(&[u8]) -> T,
) -> Result<Option<T>, Unread> {
    let mut value = [0; STACK_VALUE];
    match get(&mut value) {
        Ok(size) => return Ok(Some(read(&value[..size]))),
        Err(ENODATA) => return Ok(None),
        Err(ERANGE) => {}
        Err(code) => return Err(Unread::Code(code)),
    }
    // Sized by a probe; a concurrent write growing the value past that fails ERANGE, one shrinking it answers short.
    let size = match get(&mut []) {
        // Emptied since the first read; an empty buffer would only ask for the size again.
        Ok(0) => return Ok(Some(read(&[]))),
        Ok(size) if size > MAX_VALUE => return Err(Unread::TooLarge),
        Ok(size) => size,
        Err(ENODATA) => return Ok(None),
        Err(code) => return Err(Unread::Code(code)),
    };
    let mut value = vec![0; size];
    let size = get(&mut value).map_err(Unread::Code)?.min(value.len());
    Ok(Some(read(&value[..size])))
}

// The stored size, never past a non-empty buffer; an empty buffer only asks for the size.
fn get(path: &CStr, value: &mut [u8]) -> Result<usize, i32> {
    // SAFETY: both names are NUL-terminated and the kernel writes at most value.len() bytes; a zero length writes nothing.
    let size = unsafe {
        lgetxattr(
            path.as_ptr(),
            ATTR.as_ptr(),
            value.as_mut_ptr().cast(),
            value.len(),
        )
    };
    usize::try_from(size).map_err(|_| errno())
}

// Sample input: a file Dolphin tagged "Red,Blue" answers Some of those bytes; untagged answers None.
pub fn read_raw(path: &Path) -> Result<Option<Vec<u8>>, FleaError> {
    with_value(path, <[u8]>::to_vec).map_err(|why| match why {
        Unread::Code(code) => io_err("tags", path, code),
        Unread::Name => unnameable(path),
        Unread::TooLarge => FleaError {
            where_: "tags".into(),
            path: path.to_string_lossy().into(),
            msg: "the stored tags are too large to read".into(),
        },
    })
}

// The names of NAMES one row shows, in stored order without repeats, or the code of a read the kernel refused.
pub(super) fn known_names(path: &Path) -> Result<Vec<&'static str>, i32> {
    #[cfg(test)]
    super::tagreadprobe::observe(path);
    let names = with_value(path, |raw| {
        let mut names = Vec::new();
        for part in raw.split(|byte| *byte == b',') {
            if let Some(name) = known(String::from_utf8_lossy(part).trim())
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
        names
    });
    match names {
        Ok(names) => Ok(names.unwrap_or_default()),
        Err(Unread::Code(code)) => Err(code),
        Err(Unread::Name | Unread::TooLarge) => Ok(Vec::new()),
    }
}

// Every stored tag name, or the kernel errno when lgetxattr refused (ENOTSUP is per-file on layered/local mounts).
pub(super) fn read_names(path: &Path) -> Result<Vec<String>, i32> {
    #[cfg(test)]
    super::tagreadprobe::observe(path);
    if forced_unsupported() {
        return Err(ENOTSUP);
    }
    match with_value(path, parse) {
        Ok(names) => Ok(names.unwrap_or_default()),
        Err(Unread::Code(code)) => Err(code),
        Err(Unread::Name | Unread::TooLarge) => Ok(Vec::new()),
    }
}

pub fn read(path: &Path) -> Result<Vec<String>, FleaError> {
    #[cfg(test)]
    super::tagreadprobe::observe(path);
    Ok(read_raw(path)?.map(|raw| parse(&raw)).unwrap_or_default())
}

#[cfg(test)]
thread_local! {
    // Tests drive the refusal without a foreign filesystem; the seam is per thread and absent from a release build.
    pub static FORCE_UNSUPPORTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    // Counts support probes on this thread, so a test pins how often a directory is asked.
    pub static PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    // Counts copy_tags calls on this thread, so a test pins the copy_node branch.
    pub static COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    // The next file copied answers ENOTSUP and the ones after it do not, as on a pooled mount.
    pub static REFUSE_ONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn forced_unsupported() -> bool {
    FORCE_UNSUPPORTED.with(|f| f.get())
}

#[cfg(not(test))]
fn forced_unsupported() -> bool {
    false
}

fn probe_code(path: &Path) -> Result<(), i32> {
    #[cfg(test)]
    PROBES.with(|probes| probes.set(probes.get() + 1));
    let cpath = match cpath(path) {
        Ok(path) => path,
        // A name that cannot be represented fails later with its own sentence, not here.
        Err(_) => return Ok(()),
    };
    // SAFETY: both names are NUL-terminated, and a null buffer of length 0 only asks for the size.
    let size = unsafe { lgetxattr(cpath.as_ptr(), ATTR.as_ptr(), std::ptr::null_mut(), 0) };
    if size >= 0 {
        return Ok(());
    }
    match errno() {
        ENODATA => Ok(()),
        code => Err(code),
    }
}

// None when tags may be written; Some refusal naming the filesystem when they cannot.
pub fn support_error(path: &Path) -> Option<FleaError> {
    if forced_unsupported() {
        return Some(refusal(path));
    }
    match probe_code(path) {
        Ok(()) => None,
        Err(code) if code == ENOTSUP => Some(refusal(path)),
        // A missing or unreadable file fails later with its own sentence when it is read.
        Err(_) => None,
    }
}

// The once-per-directory probe: false only where the filesystem refuses user attributes, so a transient error never hides the row.
pub fn dir_supports(path: &Path) -> bool {
    if forced_unsupported() {
        return false;
    }
    !matches!(probe_code(path), Err(code) if code == ENOTSUP)
}

// Sample refusal: where "settags", naming the filesystem that cannot hold the attribute.
fn refusal(path: &Path) -> FleaError {
    let fs = crate::backend::fsinfo::read(path)
        .map(|info| info.name)
        .unwrap_or_else(|| "unknown".into());
    FleaError {
        where_: "settags".into(),
        path: path.to_string_lossy().into(),
        msg: format!("{} does not support file tags, so nothing was changed", fs),
    }
}

fn write_raw(path: &Path, value: &[u8]) -> Result<(), FleaError> {
    let cpath = cpath(path)?;
    // SAFETY: both names are NUL-terminated and value is readable for value.len() bytes.
    let done = unsafe {
        lsetxattr(
            cpath.as_ptr(),
            ATTR.as_ptr(),
            value.as_ptr() as *const c_void,
            value.len(),
            0,
        )
    };
    if done == 0 {
        Ok(())
    } else {
        Err(io_err("settags", path, errno()))
    }
}

fn remove(path: &Path) -> Result<(), FleaError> {
    let cpath = cpath(path)?;
    // SAFETY: both names are NUL-terminated and alive for the call.
    let done = unsafe { lremovexattr(cpath.as_ptr(), ATTR.as_ptr()) };
    if done == 0 {
        return Ok(());
    }
    match errno() {
        // Already absent is the state asked for.
        ENODATA => Ok(()),
        code => Err(io_err("settags", path, code)),
    }
}

// Sample input: ["Red", "Custom"] writes b"Red,Custom"; [] removes the attribute.
pub fn write_names(path: &Path, names: &[String]) -> Result<(), FleaError> {
    if names.is_empty() {
        remove(path)
    } else {
        write_raw(path, &join(names))
    }
}

// Restores one file's previous attribute exactly, absent included, which is what undo records.
pub fn restore(path: &Path, before: &Option<Vec<u8>>) -> Result<(), FleaError> {
    match before {
        Some(bytes) => write_raw(path, bytes),
        None => remove(path),
    }
}

// Sample output: a file tagged Red and Custom answers ["Red","Custom"], so Properties shows a foreign word too.
pub fn names_json(path: &Path) -> String {
    let names = read(path).unwrap_or_default();
    format!(
        "[{}]",
        names
            .iter()
            .map(|name| format!("\"{}\"", crate::json::escape(name)))
            .collect::<Vec<_>>()
            .join(",")
    )
}

// A cross-device copy carries the tags onto the new item; a destination without user xattrs keeps it and hears nothing.
pub fn copy_tags(src: &Path, dst: &Path) {
    #[cfg(test)]
    COPIES.with(|calls| calls.set(calls.get() + 1));
    if let Ok(Some(bytes)) = read_raw(src) {
        let _ = write_raw(dst, &bytes);
    }
}

// The same through the destination's descriptor, which reaches an O_TMPFILE inode that has no name yet; false when the source's file system keeps no tags.
pub fn copy_tags_onto(src: &Path, dst: &std::fs::File) -> bool {
    use std::os::unix::io::AsRawFd;
    #[cfg(test)]
    COPIES.with(|calls| calls.set(calls.get() + 1));
    let stored = if forced_unsupported() {
        Err(Unread::Code(ENOTSUP))
    } else {
        with_value(src, <[u8]>::to_vec)
    };
    #[cfg(test)]
    let stored = if REFUSE_ONE.take() { Err(Unread::Code(ENOTSUP)) } else { stored };
    if let Ok(Some(bytes)) = &stored {
        // SAFETY: dst holds the descriptor open, the name is NUL-terminated and bytes is readable for its length.
        unsafe {
            fsetxattr(
                dst.as_raw_fd(),
                ATTR.as_ptr(),
                bytes.as_ptr() as *const c_void,
                bytes.len(),
                0,
            )
        };
    }
    !matches!(stored, Err(Unread::Code(ENOTSUP)))
}

// Test seam: the copy_tags calls this thread made since the last read.
#[cfg(test)]
pub fn test_take_copies() -> usize {
    COPIES.with(|calls| calls.replace(0))
}

pub use super::tagsedit::apply;

#[cfg(test)]
pub(crate) static SEAM: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
#[path = "tags_tests.rs"]
mod tests;
