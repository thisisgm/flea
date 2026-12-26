// Archive preview listing: plain .zip reads its tail central directory in safe Rust; anything else runs the jailed tool.
use super::super::archive::{Formats, Reader};
use super::super::archivelist::{
    clear_counts, parse_reader, Contents, Entry, ARCHIVE_NAME_CAP, ARCHIVE_READ_MS,
};
use super::super::archivespec::ListSpec;
use super::super::imagesize;
use super::super::imgthumb::container::Input;
use super::super::imgthumb::zip_directory::{visit_central_directory, VisitStatus};
use super::super::jail;
use super::super::regfile::RegularFile;
use super::super::sandbox;
use std::fmt::Write as _;
use std::io::{Read, Seek};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;
use unicode_normalization::{is_nfc, UnicodeNormalization};

const SIGKILL: i32 = 9;
// Streamed in 256 KiB chunks, so 64 MiB of central directory costs O(1) memory and covers ~1M entries.
pub(super) const MAX_LIST_DIRECTORY: u64 = 64 * 1024 * 1024;
const LOCAL_SIZE: u64 = 30;
const FLAG_UTF8: u16 = 0x0800;
const FLAG_UNSUPPORTED_ENC: u16 = 0x2040;
const EXTRA_UNICODE_PATH: u16 = 0x7075;

#[cfg(test)]
thread_local! {
    static JAIL_SPAWNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn count_jail_spawns<T>(f: impl FnOnce() -> T) -> (T, usize) {
    JAIL_SPAWNS.with(|c| c.set(0));
    let out = f();
    (out, JAIL_SPAWNS.with(|c| c.get()))
}

pub(super) enum Outcome {
    Ready(Contents),
    Fallback,
    Cancelled,
}

pub(super) fn list(
    path: &Path,
    formats: &Formats,
    opened: Option<&mut RegularFile>,
    head: &[u8],
    moved: &mut bool,
    progress: &mut dyn FnMut() -> bool,
) -> Contents {
    let failed = Contents {
        failed: true,
        ..Default::default()
    };
    if formats.reader_for(path) == Some(Reader::Bsdtar) && is_zip_path(path) {
        let outcome = if !*moved && opened.is_some() && head.len() < imagesize::PROBE {
            list_from_reader(head, std::io::Cursor::new(head), progress)
        } else if let Some(file) = opened {
            *moved = true;
            list_from_reader(head, file, progress)
        } else {
            Outcome::Fallback
        };
        match outcome {
            Outcome::Ready(contents) => return contents,
            Outcome::Cancelled => return failed,
            Outcome::Fallback => {}
        }
    }
    let (inner, spec) = match formats.list_argv(path) {
        Some(v) => v,
        None => return failed,
    };
    list_jailed(path, &inner, &spec)
}

// A parallel xz that failed gives bsdtar one read alone; a read that used up its time never gets a second one.
fn list_jailed(path: &Path, inner: &[String], spec: &ListSpec) -> Contents {
    let (contents, timed_out) = run_list(path, inner, spec);
    if contents.failed && !timed_out
        && let Some(plain) = super::super::archive::xz::strip_program(inner)
    {
        return run_list(path, &plain, spec).0;
    }
    contents
}

fn run_list(path: &Path, inner: &[String], spec: &ListSpec) -> (Contents, bool) {
    let failed = Contents {
        failed: true,
        ..Default::default()
    };
    if !sandbox::available() {
        return (failed, false);
    }
    let mut full = sandbox::wrap_readonly(inner, path);
    sandbox::add_status(&mut full, inner.len());
    #[cfg(test)]
    JAIL_SPAWNS.with(|c| c.set(c.get() + 1));
    let mut jailed = match jail::spawn_jailed(&full, |cmd| {
        cmd.stdin(std::process::Stdio::null());
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::null());
    }) {
        Ok(j) => j,
        Err(_) => return (failed, false),
    };
    let pid = jailed.child.id() as i32;
    let sandbox_pid = Arc::clone(&jailed.sandbox_pid);
    // The group ends bwrap and the sandbox pid ends the tool --new-session hid; the child is still ours until wait() reaps it.
    let watchdog = Watchdog::start(
        std::time::Duration::from_millis(ARCHIVE_READ_MS),
        move || {
            jail::kill_sandbox(&sandbox_pid, pid);
            let _ = crate::procsignal::signal_group(pid, SIGKILL);
        },
    );
    let mut contents = match jailed.child.stdout.take() {
        Some(out) => parse_reader(std::io::BufReader::new(out), spec),
        None => {
            watchdog.disarm();
            return (failed, false);
        }
    };
    let cut_short = contents.failed;
    // A read cut short at its deadline leaves the tool alive, so the kills happen BEFORE disarm stands the watchdog down.
    if contents.failed {
        jail::kill_sandbox(&jailed.sandbox_pid, pid);
        let _ = crate::procsignal::signal_group(pid, SIGKILL);
    }
    // The watchdog's kill ends a quiet tool's pipe like a normal end, so only the watchdog itself can tell that time ran out.
    let timed_out = watchdog.disarm() || cut_short;
    // A failed archive listing gets a separate flag from a successful empty list.
    match jailed.child.wait() {
        Ok(status) if status.success() => {}
        _ => contents.failed = true,
    }
    // The exit status arrives after parsing, so failure discards partial counts.
    if contents.failed {
        clear_counts(&mut contents);
    }
    (contents, timed_out)
}

fn is_zip_path(path: &Path) -> bool {
    let bytes = path.as_os_str().as_bytes();
    bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".zip")
}

pub(super) fn list_from_reader<R: Read + Seek>(
    head: &[u8],
    reader: R,
    progress: &mut dyn FnMut() -> bool,
) -> Outcome {
    if !head.starts_with(b"PK\x03\x04") && !head.starts_with(b"PK\x05\x06") {
        return Outcome::Fallback;
    }
    let Ok(mut input) = Input::new(reader) else {
        return Outcome::Fallback;
    };
    let mut contents = Contents::default();
    let mut prev_local: Option<u64> = None;
    let status = visit_central_directory(
        &mut input,
        MAX_LIST_DIRECTORY,
        progress,
        &mut |entry, cd_start| {
            // Confirm entry 0 starts at byte 0 with a real local header and entries stay in local-offset order.
            match prev_local {
                None if !head.starts_with(b"PK\x03\x04") || entry.local != 0 => return false,
                Some(prev) if entry.local <= prev => return false,
                _ => {}
            }
            if entry
                .local
                .checked_add(LOCAL_SIZE)
                .and_then(|v| v.checked_add(entry.packed))
                .is_none_or(|end| end > cd_start)
            {
                return false;
            }
            if entry.flags & FLAG_UNSUPPORTED_ENC != 0
                || entry.name.is_empty()
                || has_mixed_separators(entry.name)
            {
                return false;
            }
            let system = entry.made_by >> 8;
            let unix_type = (entry.ext_attr >> 16) & 0o170000;
            // Symlinks and special Unix file types need local data or special modes, so bsdtar handles them.
            if system == 3 && !matches!(unix_type, 0 | 0o100000 | 0o040000) {
                return false;
            }
            let is_dir = entry.name.ends_with(b"/")
                || entry.name.ends_with(b"\\")
                || (system == 0 && (entry.ext_attr & 0x10) != 0)
                || (system == 3 && unix_type == 0o040000);
            let Some(unpacked) = contents.unpacked.checked_add(entry.expanded) else {
                return false;
            };
            contents.entries += 1;
            contents.unpacked = unpacked;
            if !is_archive_root_bytes(entry.name) {
                contents.produced_entries += 1;
            }
            if contents.names.len() < ARCHIVE_NAME_CAP {
                if has_extra_tag(entry.extra, EXTRA_UNICODE_PATH) {
                    return false;
                }
                let Some(decoded) = decode_bsdtar_name(entry.name, entry.flags & FLAG_UTF8 != 0)
                else {
                    return false;
                };
                let trimmed = decoded.trim_end_matches('/');
                if !trimmed.is_empty() {
                    contents.names.push(Entry {
                        name: trimmed.to_string(),
                        is_dir,
                    });
                }
            }
            prev_local = Some(entry.local);
            true
        },
    );
    match status {
        VisitStatus::Done => Outcome::Ready(contents),
        VisitStatus::Aborted => Outcome::Cancelled,
        VisitStatus::Fallback => Outcome::Fallback,
    }
}

fn is_archive_root_bytes(name: &[u8]) -> bool {
    name.split(|&b| b == b'/' || b == b'\\')
        .all(|part| part.is_empty() || part == b".")
}

fn has_extra_tag(mut extra: &[u8], tag: u16) -> bool {
    while extra.len() >= 4 {
        let ident = u16::from_le_bytes([extra[0], extra[1]]);
        let len = usize::from(u16::from_le_bytes([extra[2], extra[3]]));
        if ident == tag {
            return true;
        }
        let Some(rest) = extra.get(4 + len..) else {
            return false;
        };
        extra = rest;
    }
    false
}

fn is_bsdtar_verbatim(c: char) -> bool {
    !c.is_control()
        && !matches!(
            c,
            '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202F}' | '\u{FEFF}'
        )
}

fn has_mixed_separators(name: &[u8]) -> bool {
    name.contains(&b'/') && name.contains(&b'\\')
}

// Match bsdtar -tvf under LC_ALL=C.UTF-8: \ -> / only when no / is present, NFC when UTF-8 flag is set, octal for invalid bytes.
fn decode_bsdtar_name(raw: &[u8], utf8_flag: bool) -> Option<String> {
    if has_mixed_separators(raw) {
        return None;
    }
    let mut normalized = Vec::with_capacity(raw.len());
    for &b in raw {
        normalized.push(if b == b'\\' { b'/' } else { b });
    }
    if utf8_flag {
        let text = std::str::from_utf8(&normalized).ok()?;
        let out = if text.is_ascii() || is_nfc(text) {
            text.to_string()
        } else {
            text.nfc().collect()
        };
        if out.starts_with(char::is_whitespace) || !out.chars().all(is_bsdtar_verbatim) {
            return None;
        }
        return Some(out);
    }
    let mut out = String::with_capacity(normalized.len());
    for chunk in normalized.utf8_chunks() {
        let valid = chunk.valid();
        if !valid.chars().all(is_bsdtar_verbatim) {
            return None;
        }
        out.push_str(valid);
        for &b in chunk.invalid() {
            let _ = write!(out, "\\{:03o}", b);
        }
    }
    if out.starts_with(char::is_whitespace) {
        return None;
    }
    Some(out)
}

// Channel-backed watchdog so the thread wakes as soon as the read finishes instead of sleeping per step.
pub(super) struct Watchdog {
    stop: std::sync::mpsc::Sender<()>,
    handle: std::thread::JoinHandle<bool>,
}

impl Watchdog {
    pub(super) fn start(
        budget: std::time::Duration,
        on_timeout: impl FnOnce() + Send + 'static,
    ) -> Self {
        let (stop, rx) = std::sync::mpsc::channel::<()>();
        let handle = std::thread::spawn(move || {
            let fired = matches!(
                rx.recv_timeout(budget),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            );
            if fired {
                on_timeout();
            }
            fired
        });
        Self { stop, handle }
    }

    // Whether the budget ran out before this call; a watchdog that panicked had started its kill.
    pub(super) fn disarm(self) -> bool {
        let _ = self.stop.send(());
        self.handle.join().unwrap_or(true)
    }
}

#[cfg(test)]
#[path = "metareq_archive_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "metareq_archive_xz_tests.rs"]
mod xz_tests;
