//! Publishes keys.toml as a compare-and-swap: writers queue on a lock, the new text waits in a temp file of its own, and a swap that displaced any file but the one compared is undone.
use super::{Refusal, Seen, MAX_BYTES};
use crate::executable_file::{exchange, rename_new};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

// The windows of one process queue here even where the folder's filesystem has no flock.
static WRITERS: Mutex<()> = Mutex::new(());

#[path = "user_staged.rs"]
mod staged;
use staged::file_id;
pub(super) use staged::Temp;

fn failed(what: &str, path: &Path, error: std::io::Error) -> Refusal {
    Refusal::Failed(format!("{what} {}: {error}", path.display()))
}

/// Writes `after` only while the file still reads as `seen_then`; a file changed by anyone, at any step, stays as they left it.
pub(super) fn publish(path: &Path, seen_then: &Seen, after: &str) -> Result<(), Refusal> {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(|e| failed("could not make the folder for", path, e))?;
    let _queue = WRITERS.lock().unwrap_or_else(PoisonError::into_inner);
    let _lock = lock(dir)?;
    hook::reach(hook::Step::Locked);
    match seen_then {
        Seen::Absent => create(path, after),
        Seen::Text(before) => replace(path, before, after),
    }
}

// flock(2) on the folder: every Flea writer of this file waits its turn, in any window or process, and no lock file is left.
fn lock(dir: &Path) -> Result<Option<File>, Refusal> {
    let folder = File::open(dir).map_err(|e| failed("could not open", dir, e))?;
    match crate::uistore::wait_for_lock(&folder) {
        Ok(true) => Ok(Some(folder)),
        Ok(false) => Err(Refusal::Failed(format!(
            "{} stayed locked by another writer",
            dir.display()
        ))),
        // A filesystem with no flock keeps this process's queue and the swap's own comparison.
        Err(e) if matches!(e.kind(), ErrorKind::Unsupported | ErrorKind::InvalidInput) => Ok(None),
        Err(e) => Err(failed("could not lock", dir, e)),
    }
}

// A file nobody has made yet: published under its name only while that name is still free.
fn create(path: &Path, after: &str) -> Result<(), Refusal> {
    let temp = Temp::new(path, 0o644, after).map_err(Refusal::Failed)?;
    hook::reach(hook::Step::Staged);
    match rename_new(temp.path(), path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(Refusal::Changed),
        Err(e) => Err(failed("could not create", path, e)),
    }
}

fn replace(path: &Path, before: &str, after: &str) -> Result<(), Refusal> {
    // Through the symlink a dotfiles manager may have put here, and pinned: the file opened is the file compared.
    let real = fs::canonicalize(path).map_err(|e| failed("could not resolve", path, e))?;
    let pinned =
        crate::backend::regfile::open_if_regular_with_meta(&real, crate::oflags::O_NOFOLLOW);
    let (mut pinned, meta) = match pinned.map(|(file, meta)| (file.into_inner(), meta)) {
        Ok(opened) => opened,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(Refusal::Changed),
        Err(e) => return Err(failed("could not open", &real, e)),
    };
    let compared = file_id(&meta);
    let mut unchanged = || text_of(&mut pinned).as_deref() == Some(before);
    if !unchanged() {
        return Err(Refusal::Changed);
    }
    #[cfg(unix)]
    let mode = meta.permissions().mode() & 0o7777;
    #[cfg(not(unix))]
    let mode = 0o644u32;
    let temp = Temp::new(&real, mode, after).map_err(Refusal::Failed)?;
    hook::reach(hook::Step::Staged);
    let names = |at: &Path| fs::symlink_metadata(at).is_ok_and(|now| file_id(&now) == compared);
    let resolves = || fs::canonicalize(path).is_ok_and(|now| now == real);
    let staged = fs::symlink_metadata(temp.path()).ok().map(|meta| file_id(&meta));
    let swapped =
        hook::exchange(temp.path(), &real).map_err(|e| failed("could not replace", &real, e))?;
    hook::reach(hook::Step::Swapped);
    // After a swap the temp name holds whatever was displaced: the file compared, or one written since.
    let displaced = if swapped { temp.path() } else { &real };
    let held = names(displaced) && resolves() && unchanged();
    match (swapped, held) {
        // The temp name now holds the file this write compared and replaced, which goes with the name.
        (true, true) => {
            let _ = fs::remove_file(temp.path());
            Ok(())
        }
        // The other version goes back under its name unless another write already took its place. A file that is
        // neither this write's nor the one compared is never removed.
        (true, false) => {
            let still_staged = staged.is_some()
                && fs::symlink_metadata(&real).ok().map(|meta| file_id(&meta)) == staged;
            if still_staged {
                let _ = exchange(temp.path(), &real);
            } else if names(temp.path()) {
                let _ = fs::remove_file(temp.path());
            }
            Err(Refusal::Changed)
        }
        // No atomic swap on this filesystem: the comparison just made is the last one before the rename.
        (false, true) => {
            fs::rename(temp.path(), &real).map_err(|e| failed("could not replace", &real, e))
        }
        (false, false) => Err(Refusal::Changed),
    }
}

// The pinned file's whole text now; None once it is too large or no longer text.
fn text_of(file: &mut File) -> Option<String> {
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut text = String::new();
    let read = file
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .ok()?;
    (read <= MAX_BYTES).then_some(text)
}

#[cfg(not(test))]
mod hook {
    pub(super) enum Step {
        Locked,
        Staged,
        Swapped,
    }

    pub(super) fn reach(_: Step) {}

    pub(super) use crate::executable_file::exchange;
}

// A test stands at a step of one write on its own thread, as a paused writer would leave it for another.
#[cfg(test)]
pub(super) mod hook {
    use std::cell::{Cell, RefCell};
    use std::path::Path;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in crate::keys::user) enum Step {
        Locked,
        Staged,
        Swapped,
    }

    type Barrier = Box<dyn FnMut(Step)>;

    thread_local! {
        static BARRIER: RefCell<Option<Barrier>> = const { RefCell::new(None) };
        static NO_EXCHANGE: Cell<bool> = const { Cell::new(false) };
    }

    pub(in crate::keys::user) fn at(barrier: impl FnMut(Step) + 'static) {
        BARRIER.with(|slot| *slot.borrow_mut() = Some(Box::new(barrier)));
    }

    pub(in crate::keys::user) fn without_exchange(off: bool) {
        NO_EXCHANGE.with(|flag| flag.set(off));
    }

    pub(super) fn reach(step: Step) {
        let taken = BARRIER.with(|slot| slot.borrow_mut().take());
        if let Some(mut barrier) = taken {
            barrier(step);
            BARRIER.with(|slot| *slot.borrow_mut() = Some(barrier));
        }
    }

    pub(super) fn exchange(one: &Path, other: &Path) -> std::io::Result<bool> {
        if NO_EXCHANGE.with(Cell::get) {
            return Ok(false);
        }
        crate::executable_file::exchange(one, other)
    }
}
