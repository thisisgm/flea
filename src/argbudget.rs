//! OS argv byte-budget calculation, fit checks, and ordered batch splitting.
#[cfg(all(unix, test))]
use std::os::unix::ffi::OsStrExt;

// Linux _SC_ARG_MAX is 0; 128 KiB is Linux's floor when sysconf fails.
#[cfg(unix)]
const SC_ARG_MAX: i32 = 0;
#[cfg(unix)]
const MIN_ARG_MAX_BYTES: usize = 128 * 1024;
#[cfg(not(unix))]
const WIN_ARG_MAX_BYTES: usize = 32 * 1024;
// Margin for wrapper args (systemd-run, gio desktop Exec, extra env vars).
const RESERVE_BYTES: usize = 64 * 1024;
// Linux MAX_ARG_STRLEN is 32 * PAGE_SIZE (128 KiB) for any single argv string including NUL.
pub const MAX_SINGLE_ARG_BYTES: usize = 128 * 1024;

#[cfg(unix)]
unsafe extern "C" {
    fn sysconf(name: i32) -> std::os::raw::c_long;
}

pub fn raw_arg_bytes(bytes: &[u8]) -> usize {
    bytes.len().saturating_add(1 + std::mem::size_of::<usize>())
}

pub fn uri_encoded_len(bytes: &[u8]) -> usize {
    let body: usize = bytes
        .iter()
        .map(|&b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
                1
            } else {
                3
            }
        })
        .sum();
    "file://".len().saturating_add(body)
}

pub fn available_bytes(fixed_bytes: usize) -> usize {
    #[cfg(unix)]
    let maximum = {
        // SAFETY: sysconf(_SC_ARG_MAX) reads a POSIX constant with no side effects.
        usize::try_from(unsafe { sysconf(SC_ARG_MAX) }).unwrap_or(MIN_ARG_MAX_BYTES)
    };
    #[cfg(not(unix))]
    let maximum = WIN_ARG_MAX_BYTES;
    let env: usize = std::env::vars_os()
        .map(|(k, v)| {
            k.as_encoded_bytes().len() + v.as_encoded_bytes().len() + 2 + std::mem::size_of::<usize>()
        })
        .sum();
    maximum.saturating_sub(
        env.saturating_add(RESERVE_BYTES)
            .saturating_add(fixed_bytes),
    )
}

pub fn fits_raw_in<'a>(limit: usize, items: impl IntoIterator<Item = &'a [u8]>) -> bool {
    let mut used: usize = 0;
    for bytes in items {
        if bytes.len() >= MAX_SINGLE_ARG_BYTES {
            return false;
        }
        used = used.saturating_add(raw_arg_bytes(bytes));
        if used > limit {
            return false;
        }
    }
    true
}

pub fn split_in<T>(limit: usize, items: &[T], measure: impl Fn(&T) -> usize) -> Option<Vec<&[T]>> {
    if items.is_empty() {
        return Some(Vec::new());
    }
    let (mut batches, mut start, mut used) = (Vec::new(), 0, 0usize);
    for (index, item) in items.iter().enumerate() {
        let str_len = measure(item);
        let cost = str_len.saturating_add(1 + std::mem::size_of::<usize>());
        if str_len >= MAX_SINGLE_ARG_BYTES || cost > limit {
            return None;
        }
        if index > start && used.saturating_add(cost) > limit {
            batches.push(&items[start..index]);
            start = index;
            used = cost;
        } else {
            used = used.saturating_add(cost);
        }
    }
    batches.push(&items[start..]);
    Some(batches)
}

#[cfg(test)]
#[path = "argbudget_tests.rs"]
mod tests;
