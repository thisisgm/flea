// A written file counts only once its close answers and a fresh look by name shows all of it (S8-12).
use super::link::{holds, Seen};
use crate::error::FleaError;
use std::ffi::c_int;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::os::unix::io::IntoRawFd;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

// The words for a file the destination never showed whole, beside durable::DIR_UNCONFIRMED.
pub const FILE_UNCONFIRMED: &str = "copied, but the drive did not confirm the file";
// gvfs uploads a WebDAV file after close answers, so a short landing is looked at again this often.
const RECHECK: Duration = Duration::from_millis(50);
// Every landing gets this long, whatever its size.
const LANDING_FLOOR: Duration = Duration::from_secs(10);
// Plus one second per MiB, the slowest upload a landing waits for.
const SLOWEST_BYTES_PER_SECOND: u64 = 1024 * 1024;

unsafe extern "C" {
    fn close(fd: c_int) -> c_int;
}

// Why a landed file does not count.
pub(crate) enum Unlanded {
    // close(2) or the fresh stat failed, with the error as given.
    Failed(std::io::Error),
    // The name holds something other than a regular file, or fewer bytes than were written.
    Short,
    Replaced,
    Cancelled,
}

impl Unlanded {
    pub(crate) fn error(self, op: &str, path: &Path) -> FleaError {
        let path = path.to_string_lossy();
        match self {
            Unlanded::Failed(e) => crate::error::from_io(op, &path, &e),
            Unlanded::Short | Unlanded::Replaced => FleaError {
                where_: op.to_string(),
                path: path.to_string(),
                msg: FILE_UNCONFIRMED.to_string(),
            },
            Unlanded::Cancelled => FleaError {
                where_: op.to_string(),
                path: path.to_string(),
                msg: "cancelled".to_string(),
            },
        }
    }
}

// close(2)'s own answer, where a FUSE mount reports a failed upload; dropping a File throws it away.
pub(crate) fn close_file(file: std::fs::File) -> std::io::Result<()> {
    close_with(file, fault())
}

// The same checked close for other threads, carrying this thread's test fault with it.
pub(crate) fn closer() -> impl Fn(std::fs::File) -> std::io::Result<()> + Send + Clone + 'static {
    let fault = fault();
    move |file| close_with(file, fault)
}

fn close_with(file: std::fs::File, fault: Option<i32>) -> std::io::Result<()> {
    // Linux frees the descriptor whatever close answers, so a failed close is never retried.
    let closed = unsafe { close(file.into_raw_fd()) };
    #[cfg(test)]
    if let Some(settle) = AFTER_CLOSE.with(|slot| slot.take()) {
        settle();
    }
    if let Some(errno) = fault {
        return Err(std::io::Error::from_raw_os_error(errno));
    }
    if closed != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

// What the open file was before its close. A FUSE upload can set its length and date after that, and only its inode holds.
#[derive(Clone, Copy)]
pub(super) enum Written<'a> {
    // The file had its name all along on a drive that keeps change times, so an edit that puts the date back shows as well.
    Exact(&'a Metadata),
    Whole(&'a Metadata),
    Settling(&'a Metadata),
    // The open file could not be read, so nothing at the name can be told from another writer's file.
    Unknown,
}

impl<'a> Written<'a> {
    pub(super) fn of(seen: &'a std::io::Result<Metadata>, settling: bool, steady: bool) -> Self {
        match seen {
            Ok(meta) if settling => Written::Settling(meta),
            Ok(meta) if steady => Written::Exact(meta),
            Ok(meta) => Written::Whole(meta),
            Err(_) => Written::Unknown,
        }
    }

    fn is(self, landed: &Metadata) -> bool {
        let inode = |meta: &Metadata| (meta.dev(), meta.ino());
        let bytes = |meta: &Metadata| (inode(meta), meta.len(), meta.mtime(), meta.mtime_nsec());
        match self {
            Written::Exact(was) => bytes(was) == bytes(landed) && (was.ctime(), was.ctime_nsec()) == (landed.ctime(), landed.ctime_nsec()),
            Written::Whole(was) => bytes(was) == bytes(landed),
            Written::Settling(was) => inode(was) == inode(landed),
            Written::Unknown => false,
        }
    }
}

// GVFS can finish an upload after close, so count it only after a fresh stat sees the requested length.
pub(super) fn confirm(
    p: &mut super::Progress, len: u64, dst: super::At<'_>, w: Option<std::fs::File>,
    written: Written<'_>, proof: Option<&super::proof::Proof>,
) -> Result<Metadata, FleaError> {
    let result = w.map_or(Ok(()), close_file).map_err(Unlanded::Failed)
        .and_then(|()| await_landed(dst.at, len, p.cancel))
        .and_then(|meta| matches_written(written, meta))
        .and_then(|meta| proved(proof, dst.at, None, meta, p.cancel));
    let meta = result.map_err(|error| {
        if proof.is_some() {
            return unverified(p, dst, error);
        }
        land_failed(p, dst, written, error)
    })?;
    super::remember_landed(p, &meta);
    Ok(meta)
}

pub(super) fn proved(
    proof: Option<&super::proof::Proof>, at: &Path, file: Option<&std::fs::File>,
    landed: Metadata, cancel: &AtomicBool,
) -> Result<Metadata, Unlanded> {
    let Some(proof) = proof else { return Ok(landed) };
    let checked = proof.verify(file, at, cancel).map_err(|_| {
        if cancel.load(Ordering::Relaxed) { Unlanded::Cancelled } else { Unlanded::Replaced }
    })?;
    matches_written(Written::Exact(&landed), checked)
}

// The staged inode must be the one the final name shows, even when another file has the requested length.
pub(super) fn matches_written(written: Written<'_>, landed: Metadata) -> Result<Metadata, Unlanded> {
    if written.is(&landed) { Ok(landed) } else { Err(Unlanded::Replaced) }
}

// What the name shows after a landing that failed, while it is still the file this copy wrote.
pub(super) fn still_written(written: Written<'_>, at: &Path) -> Option<Metadata> {
    let meta = at.symlink_metadata().ok()?;
    written.is(&meta).then_some(meta)
}

// A tree's held parent can still be under a hidden name, so spell it without probing the share.
pub(super) fn reported_path(dst: super::At<'_>) -> std::path::PathBuf {
    if let Ok(tail) = dst.at.strip_prefix("/proc/self/fd")
        && let Some(fd) = tail.iter().next()
        && let Ok(parent) = std::fs::read_link(Path::new("/proc/self/fd").join(fd))
        && let Ok(rel) = tail.strip_prefix(fd)
        && !rel.as_os_str().is_empty()
    {
        return parent.join(rel);
    }
    crate::backend::opsreq::destdir::spelled(dst.named).into_owned()
}

pub(super) fn unverified(p: &mut super::Progress, dst: super::At, error: Unlanded) -> FleaError {
    let path = reported_path(dst);
    super::regular::retain_unverified(p, Some(path), error.error("copy", dst.named))
}

pub(super) fn land_failed(p: &mut super::Progress, dst: super::At, written: Written<'_>, error: Unlanded) -> FleaError {
    // A name that shows another file is not this copy's to take back, whatever ended the landing.
    let Some(meta) = still_written(written, dst.at).filter(|_| !matches!(error, Unlanded::Replaced)) else {
        p.note_unverified_remnant();
        return error.error("copy", dst.named);
    };
    super::remember_landed(p, &meta);
    super::left_partial(p, dst.named, error.error("copy", dst.named))
}

// A link or node this copy just made, read once by its name. Another item there by now belongs to somebody else, so it is
// neither recorded nor journaled, and the error names it. One that the drive hides can be either. It counts as copied, but it
// gets no record, and the mark on the copy keeps every removal that would go by it from starting.
pub(super) fn made(p: &mut super::Progress, dst: super::At, look: impl FnOnce(&Metadata) -> Seen) -> Result<(), FleaError> {
    let looked = dst.at.symlink_metadata().ok().map(|meta| (look(&meta), meta));
    let Some((seen, meta)) = looked.filter(|(seen, _)| *seen == Seen::Ours || *seen == Seen::Hidden && p.durability.is_some()) else {
        p.note_unverified_remnant();
        return Err(super::regular::torn_error(p, dst));
    };
    super::remember_landed(p, &meta);
    if seen == Seen::Hidden {
        p.note_unverified_remnant();
    } else if let Some(writer) = p.manifest.as_mut() {
        writer.record(dst.named, &meta);
    }
    Ok(())
}

// A regular file of `len` bytes at `at`, looked up by name each time; a FUSE upload still running is waited for.
pub(crate) fn await_landed(at: &Path, len: u64, cancel: &AtomicBool) -> Result<Metadata, Unlanded> {
    let deadline = landing_deadline(len);
    loop {
        match fresh_len(at) {
            Ok((meta, Some(have))) if have == len => return Ok(meta),
            Ok((_, None)) => return Err(Unlanded::Short),
            Ok(_) => {}
            Err(e) => return Err(Unlanded::Failed(e)),
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(Unlanded::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(Unlanded::Short);
        }
        std::thread::sleep(RECHECK);
    }
}

// The moved item's kind and, for a file, its size or, for a link, its target, as the destination shows them now; anything else
// keeps the source.
pub(crate) fn same_as_source(src: &Path, dst: &Path) -> Result<Metadata, Unlanded> {
    let source = src.symlink_metadata().map_err(Unlanded::Failed)?;
    let landed = dst.symlink_metadata().map_err(Unlanded::Failed)?;
    if source.file_type() != landed.file_type() {
        return Err(Unlanded::Short);
    }
    if source.is_file() {
        let (landed, size) = fresh_len(dst).map_err(Unlanded::Failed)?;
        return (size == Some(source.len())).then_some(landed).ok_or(Unlanded::Short);
    }
    if source.is_symlink() {
        let target = std::fs::read_link(src).map_err(Unlanded::Failed)?;
        return (holds(dst, &landed, target.as_os_str()) == Seen::Ours).then_some(landed).ok_or(Unlanded::Replaced);
    }
    Ok(landed)
}

// The look and the length it showed, None for anything but a regular file.
fn fresh_len(at: &Path) -> std::io::Result<(Metadata, Option<u64>)> {
    let meta = at.symlink_metadata()?;
    if !meta.is_file() {
        return Ok((meta, None));
    }
    #[cfg(test)]
    if let Some(short) = SHORT_LOOKS.with(|v| v.get()).filter(|left| *left > 0) {
        SHORT_LOOKS.with(|v| v.set(Some(short - 1)));
        let short = meta.len().saturating_sub(1);
        return Ok((meta, Some(short)));
    }
    let len = meta.len();
    Ok((meta, Some(len)))
}

#[cfg(test)]
thread_local! {
    static AFTER_CLOSE: std::cell::Cell<Option<Box<dyn FnOnce()>>> = std::cell::Cell::new(None);
    static CLOSE_FAULT: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static SHORT_LOOKS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static NO_WAIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(super) fn test_after_close(settle: impl FnOnce() + 'static) {
    AFTER_CLOSE.with(|slot| slot.set(Some(Box::new(settle))));
}

// Sample input: test_fail_closes(Some(5)) makes every close on this thread, and on closers it starts, close and answer EIO.
#[cfg(test)]
pub(crate) fn test_fail_closes(errno: Option<i32>) {
    CLOSE_FAULT.with(|v| v.set(errno));
}

// Sample input: test_short_looks(Some(2)) shows the next two fresh stats one byte short, as gvfs does mid-upload.
#[cfg(test)]
pub(crate) fn test_short_looks(looks: Option<usize>) {
    SHORT_LOOKS.with(|v| v.set(looks));
}

// A test of a landing that never completes ends at the first short look instead of the real deadline.
#[cfg(test)]
pub(crate) fn test_no_wait(on: bool) {
    NO_WAIT.with(|v| v.set(on));
}

#[cfg(test)]
fn fault() -> Option<i32> {
    CLOSE_FAULT.with(|v| v.get())
}

#[cfg(not(test))]
fn fault() -> Option<i32> {
    None
}

// The floor plus one second per MiB written, the slowest upload a landing waits for.
fn landing_deadline(len: u64) -> Instant {
    #[cfg(test)]
    if NO_WAIT.with(|v| v.get()) {
        return Instant::now();
    }
    Instant::now() + LANDING_FLOOR + Duration::from_secs(len / SLOWEST_BYTES_PER_SECOND)
}
