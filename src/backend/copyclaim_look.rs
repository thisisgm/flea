// Reads the saved records on a worker of its own, because the drive that holds them can stop answering like any other.
// The worker opens a record only when the undo asks for the next one. So one is open at a time however many there are, and
// those read before a slow drive used up the wait are settled by then. A look changes nothing, so one that nobody waits
// for any more leaves its record as it was.
use super::super::{open_record, owner_dir, Saved, PREFIX};
use super::{Held, Slot, POLL};
use crate::backend::copyfile::held_path;
use crate::backend::iomount::CALL_DEADLINE;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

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

// Where a look that ended early had got to: the last record it handed over, or the one it began with when that took the
// whole wait. The next look begins after it, so on a slow drive the records that cannot go back, or one that never
// answers in time, do not keep the others waiting for good.
static REACHED: Mutex<Option<OsString>> = Mutex::new(None);

fn reached() -> MutexGuard<'static, Option<OsString>> {
    REACHED.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) struct Entry {
    pub(super) saved: io::Result<Saved>,
    pub(super) held: Held,
    // How many names come after this one.
    pub(super) left: usize,
}

pub(super) enum Looked {
    Read(Box<Entry>),
    // The record is there and could not be opened.
    Unopened(OsString, io::Error),
    End,
    // The wait ended first.
    Silent,
    Cancelled,
    // Every worker is out on another drive.
    Busy,
}

struct Worker {
    ask: Sender<Slot>,
    answers: Receiver<io::Result<Looked>>,
}

impl Worker {
    fn start(root: PathBuf, looking: Looking) -> io::Result<Self> {
        let ((ask, asked), (tx, answers)) = (channel(), channel());
        std::thread::Builder::new().name("undo-records".into()).spawn(move || {
            read(&root, &asked, &tx);
            drop(looking);
        })?;
        Ok(Self { ask, answers })
    }
}

pub(super) struct Look {
    root: PathBuf,
    // What is left of the wait for this drive, over every record of the look.
    left: Duration,
    worker: Option<Worker>,
}

impl Look {
    pub(super) fn new(root: &Path) -> Self {
        Self { root: root.to_path_buf(), left: CALL_DEADLINE, worker: None }
    }

    // The next record nobody else holds. The time its caller then takes to settle it does not count here.
    pub(super) fn next(&mut self, cancel: &AtomicBool) -> io::Result<Looked> {
        let started = Instant::now();
        let looked = self.wait(started, cancel);
        self.left = self.left.saturating_sub(started.elapsed());
        looked
    }

    fn wait(&mut self, started: Instant, cancel: &AtomicBool) -> io::Result<Looked> {
        let left = self.left;
        let ended = || {
            if cancel.load(Ordering::Acquire) {
                return Some(Looked::Cancelled);
            }
            (started.elapsed() >= left).then_some(Looked::Silent)
        };
        let worker = loop {
            if let Some(worker) = &self.worker {
                break worker;
            }
            if let Some(looking) = Looking::take() {
                self.worker = Some(Worker::start(self.root.clone(), looking)?);
            } else if let Some(ended) = ended() {
                return Ok(ended);
            } else {
                std::thread::sleep(POLL);
            }
        };
        // With the wait used up, a record opened now would be read for nobody.
        if let Some(ended) = ended() {
            return Ok(ended);
        }
        let Some(slot) = Slot::take() else { return Ok(Looked::Busy) };
        let mut asked = worker.ask.send(slot).is_ok();
        while asked {
            match worker.answers.recv_timeout(POLL) {
                Ok(answer) => return answer,
                Err(RecvTimeoutError::Disconnected) => asked = false,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(ended) = ended() {
                        return Ok(ended);
                    }
                }
            }
        }
        Err(io::Error::other("the look at the records stopped without answering"))
    }
}

// Each slot that arrives asks for one more record, and goes back with it for the worker that settles it.
fn read(root: &Path, asked: &Receiver<Slot>, answers: &Sender<io::Result<Looked>>) {
    let Ok(mut slot) = asked.recv() else { return };
    let (dir, names) = match list(root) {
        Ok(listed) => listed,
        Err(error) => {
            drop(slot);
            let _ = answers.send(Err(error));
            return;
        }
    };
    let (held, mut left) = (held_path(&dir), names.len());
    let mut first = true;
    for name in names {
        left -= 1;
        if first {
            *reached() = Some(name.clone());
        }
        let opened = name.clone();
        let looked = match open_record(&dir, &held.join(&name)) {
            Ok(None) => continue,
            Ok(Some(file)) => {
                let saved = Saved::read(&file);
                Looked::Read(Box::new(Entry { saved, held: Held { dir: Arc::clone(&dir), name, _lock: file, _slot: slot }, left }))
            }
            Err(error) => {
                drop(slot);
                Looked::Unopened(name, error)
            }
        };
        // A record nobody takes any more unlocks here, before the next look.
        if answers.send(Ok(looked)).is_err() {
            return;
        }
        first = false;
        *reached() = Some(opened);
        let Ok(next) = asked.recv() else { return };
        slot = next;
    }
    drop(slot);
    *reached() = None;
    let _ = answers.send(Ok(Looked::End));
}

fn list(root: &Path) -> io::Result<(Arc<File>, Vec<OsString>)> {
    let dir = Arc::new(owner_dir(root)?);
    let mut names = Vec::new();
    for entry in fs::read_dir(held_path(&dir))? {
        let name = entry?.file_name();
        if name.as_bytes().starts_with(PREFIX.as_bytes()) {
            names.push(name);
        }
    }
    names.sort_unstable();
    if let Some(reached) = &*reached() {
        let after = names.partition_point(|name| name <= reached);
        names.rotate_left(after);
    }
    Ok((dir, names))
}
