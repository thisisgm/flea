// Opens the folder of saved records and reads them on a worker of its own, because the drive that holds them can stop
// answering like any other. A look changes nothing, so one that nobody waits for any more leaves every record as it was.
use super::super::{open_record, owner_dir, Saved, PREFIX};
use super::{Slot, POLL};
use crate::backend::copyfile::held_path;
use crate::backend::iomount::CALL_DEADLINE;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Instant;

// One look at a time. A look that is still out means the drive is silent, so the next undo waits for it and starts no other.
static LOOKING: AtomicBool = AtomicBool::new(false);

struct Looking;

impl Looking {
    fn take() -> Option<Self> {
        LOOKING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).ok().map(|_| Self)
    }
}

impl Drop for Looking {
    fn drop(&mut self) {
        LOOKING.store(false, Ordering::Release);
    }
}

// The open file holds the record's lock until its item is settled.
pub(super) struct Entry {
    pub(super) name: OsString,
    pub(super) file: File,
    pub(super) saved: io::Result<Saved>,
}

pub(super) struct Records {
    pub(super) dir: Arc<File>,
    pub(super) entries: Vec<Entry>,
}

pub(super) enum Looked {
    Read(Records),
    // The wait ended first.
    Silent,
    Cancelled,
    // Every worker is out on another drive.
    Busy,
}

pub(super) fn look(root: &Path, cancel: &AtomicBool) -> io::Result<Looked> {
    let started = Instant::now();
    let ended = || {
        if cancel.load(Ordering::Acquire) {
            return Some(Looked::Cancelled);
        }
        (started.elapsed() >= CALL_DEADLINE).then_some(Looked::Silent)
    };
    let looking = loop {
        if let Some(looking) = Looking::take() {
            break looking;
        }
        if let Some(ended) = ended() {
            return Ok(ended);
        }
        std::thread::sleep(POLL);
    };
    let Some(slot) = Slot::take() else { return Ok(Looked::Busy) };
    let (tx, rx) = mpsc::channel();
    let root = root.to_path_buf();
    std::thread::Builder::new().name("undo-records".into()).spawn(move || {
        let read = read(&root);
        // The slot goes first, since the undo needs one for each record. Records nobody takes unlock before the next look.
        drop(slot);
        drop(tx.send(read));
        drop(looking);
    })?;
    loop {
        match rx.recv_timeout(POLL) {
            Ok(read) => return read.map(Looked::Read),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("the look at the records stopped without answering"));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if let Some(ended) = ended() {
            return Ok(ended);
        }
    }
}

fn read(root: &Path) -> io::Result<Records> {
    let dir = Arc::new(owner_dir(root)?);
    let held = held_path(&dir);
    let entries = fs::read_dir(&held)?
        .flatten()
        .map(|entry| entry.file_name())
        .filter(|name| name.as_bytes().starts_with(PREFIX.as_bytes()))
        .filter_map(|name| {
            let file = open_record(&dir, &held.join(&name))?;
            let saved = Saved::read(&file);
            Some(Entry { name, file, saved })
        })
        .collect();
    Ok(Records { dir, entries })
}
