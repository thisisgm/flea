// Files on a server, for print and convert: bounded checks, the local copy of an input and the upload of a result.
use crate::backend::{
    archivefree::format_size, copyfile, copystage, durable::Durability, fsinfo, iomount, iomount::Pace,
    menu_actions::{self, Selected}, mountinfo::MountTable, pdfcopy, regfile, renamecompat,
};
use crate::error::io_message;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

// Each step that arrives resets the silence limit, so a slow link has to bring only this much of a file in time.
const STEP_BYTES: usize = 64 * 1024;
// A file may grow a little while it is read; a server that sends more than this past the size it gave is refused.
const GROWTH_BYTES: u64 = 16 * 1024 * 1024;
// A hidden name that somebody else holds is passed over, a few times at most.
const PART_TRIES: usize = 8;

pub(super) fn mounts() -> Arc<MountTable> {
    iomount::mount_table().unwrap_or_else(|_| MountTable::empty())
}

// One question to the drive holding path: on a server it ends after a few silent seconds, or at once on a cancel.
pub(crate) fn asked<T: Send + 'static>(
    path: &Path,
    cancel: &AtomicBool,
    ask: impl FnOnce(&Path) -> T + Send + 'static,
) -> Result<T, String> {
    let owned = path.to_path_buf();
    let stop = || cancel.load(Ordering::Relaxed);
    iomount::call_paced_until(path, &mounts(), "convert", iomount::CALL_DEADLINE, &stop, move |_| ask(&owned)).map_err(|e| e.msg)
}

// The menu's own check that its items are still the same, with each item asked for as one bounded question.
pub(crate) fn unchanged(items: Option<&[Selected]>, paths: &[PathBuf], cancel: &AtomicBool) -> Result<(), String> {
    let checked = menu_actions::validate_with(items, paths, |item| {
        let held = item.clone();
        asked(&item.path, cancel, move |_| held.current().map(|_| ()))?
    });
    if checked.is_err() && cancel.load(Ordering::Relaxed) { Err("cancelled".into()) } else { checked }
}

// The bytes of one file, links followed. An unknown size counts as none, since the copy checks the room once the file is open.
pub(crate) fn size(path: &Path, cancel: &AtomicBool) -> u64 {
    asked(path, cancel, |path| path.metadata()).ok().and_then(Result::ok).map_or(0, |meta| meta.len())
}

// Copies have fixed, ordinary names: ImageMagick cannot interpret a source's brackets or coder prefix.
pub fn stage(source: &Path, dest: &Path, stop: &dyn Fn() -> bool) -> Result<(), String> {
    let table = mounts();
    if !table.is_remote(source) {
        return copy(source, dest, None, stop, &|| {});
    }
    // A zero-block statfs reports unknown room, and a work folder beside the files asks its server nothing here.
    let free = if table.is_remote(dest) { None } else { dest.parent().and_then(fsinfo::read) }
        .filter(|info| info.blocks > 0)
        .map_or(u64::MAX, |info| info.free);
    let (from, to, mount) = (source.to_path_buf(), dest.to_path_buf(), iomount::mount_key_in(source, &table));
    iomount::call_paced_until(source, &table, "convert", iomount::BULK_DEADLINE, stop, move |pace| {
        let answering = Answering::join(mount, pace);
        copy(&from, &to, Some(free), &|| pace.stopped(), &|| answering.beat())
    })
    .map_err(|e| e.msg)?
}

// free is the room for a file from a server, whose copy is held to the size it opened with; a local file has no limit.
fn copy(source: &Path, dest: &Path, free: Option<u64>, stopped: &dyn Fn() -> bool, beat: &dyn Fn()) -> Result<(), String> {
    let (mut input, meta) = regfile::open_if_regular_with_meta(source, 0).map_err(|e| io_message(&e))?;
    // The open can outlast the caller, and nobody would clear a copy made after that.
    if stopped() { return Err("cancelled".into()); }
    let limit = match free {
        None => u64::MAX,
        Some(free) if meta.len() > free => {
            return Err(format!("the file needs {}, and this computer has {} free", format_size(meta.len()), format_size(free)));
        }
        Some(_) => meta.len().saturating_add(GROWTH_BYTES),
    };
    fill(&mut input, dest, limit, stopped, beat)
}

fn fill(input: &mut dyn Read, dest: &Path, limit: u64, stopped: &dyn Fn() -> bool, beat: &dyn Fn()) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut output = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(dest).map_err(|e| io_message(&e))?;
    pdfcopy::copy_reader(&mut Steps(input), &mut output, dest, limit, stopped, beat)
}

// Reads in small steps, so that a slow link reports each one.
struct Steps<'a>(&'a mut dyn Read);

impl Read for Steps<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let most = buf.len().min(STEP_BYTES);
        loop {
            match self.0.read(&mut buf[..most]) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                done => return done,
            }
        }
    }
}

// Files copied at the same time share the link, so a step of one shows that the server still answers all of them.
static COPYING: Mutex<Vec<(PathBuf, Weak<Pace>)>> = Mutex::new(Vec::new());

fn copying() -> MutexGuard<'static, Vec<(PathBuf, Weak<Pace>)>> {
    COPYING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct Answering { mount: PathBuf, pace: Weak<Pace> }

impl Answering {
    fn join(mount: PathBuf, pace: &Arc<Pace>) -> Self {
        let pace = Arc::downgrade(pace);
        copying().push((mount.clone(), Weak::clone(&pace)));
        Self { mount, pace }
    }

    fn beat(&self) {
        for (_, pace) in copying().iter().filter(|(mount, _)| *mount == self.mount) {
            if let Some(pace) = pace.upgrade() { pace.beat(); }
        }
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        copying().retain(|(_, pace)| !Weak::ptr_eq(pace, &self.pace));
    }
}

// An sshfs copy is written in place, so it goes up under a hidden name and takes its own once whole.
// The staged file stays on a failure: a name taken meanwhile is tried again under its copy name.
pub(super) fn upload(staged: &Path, parent: &Path, dest: &Path, cancel: &AtomicBool) -> Result<(), String> {
    let mut durability = Durability::begin(parent);
    let part = put_up(staged, parent, cancel, &mut durability)?;
    if let Err(e) = renamecompat::rename_noreplace(&part, dest) {
        let _ = std::fs::remove_file(&part);
        return Err(io_message(&e));
    }
    // As with a rename done by copy, a result whose folder the server did not confirm is taken back.
    if durability.flush_dirs().is_err() {
        let _ = std::fs::remove_file(dest);
        return Err("the server did not confirm the folder, so the result was taken back".into());
    }
    let _ = std::fs::remove_file(staged);
    Ok(())
}

fn put_up(staged: &Path, parent: &Path, cancel: &AtomicBool, durability: &mut Durability) -> Result<PathBuf, String> {
    for _ in 0..=PART_TRIES {
        let part = parent.join(copystage::next_leaf());
        let mut progress = copyfile::Progress {
            cancel, on_bytes: &mut |_, _| {}, partial: None, tree: None, manifest: None,
            durability: Some(&mut *durability), for_move: false, copied_entries: 0,
        };
        let Err(error) = copyfile::copy_any(staged, &part, &mut progress) else { return Ok(part) };
        // partial names only what this copy made, so an entry that was there before is never removed.
        if let Some(left) = progress.partial.take() {
            let _ = std::fs::remove_file(left);
            return Err(error.msg);
        }
        if error.msg != "already exists" { return Err(error.msg); }
    }
    Err("no hidden name was free for the upload".into())
}

#[cfg(test)]
#[path = "printtool_server_tests.rs"]
mod tests;
