// Reads the saved records before an undo and puts back what each one names, waiting a bounded time on every mount.
use super::{open_record, owner_dir, root, Gate, Saved, PREFIX};
use crate::backend::copyfile::held_path;
use crate::backend::iomount::{mount_key_plain_in, mount_table, CALL_DEADLINE};
use crate::error::{from_io, FleaError};
use flea::bytename::ExactText as _;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc::RecvTimeoutError, Arc};
use std::time::{Duration, Instant};

// How often a wait looks at its cancel flag.
const POLL: Duration = Duration::from_millis(25);

// What one look at the saved records did: every item that is back, and why the look ended early.
#[derive(Debug, Default)]
pub(crate) struct Recovered {
    pub(crate) restored: Vec<PathBuf>,
    pub(crate) stopped: Option<FleaError>,
}

impl Recovered {
    pub(crate) fn stopped(error: FleaError) -> Self {
        Self {
            restored: Vec::new(),
            stopped: Some(error),
        }
    }

    // The one line this undo answers with instead of reversing the newest entry, or None when there was nothing to say.
    pub(crate) fn report(&self) -> Option<FleaError> {
        let Some(first) = self.restored.first() else {
            return self.stopped.clone();
        };
        let mut msg = match self.restored.len() {
            1 => "restored an item from an interrupted copy undo".to_string(),
            n => format!("restored {n} items from interrupted copy undos"),
        };
        if let Some(stopped) = &self.stopped {
            msg = format!("{msg}; {}", stopped.msg);
        }
        Some(FleaError {
            where_: "undo".into(),
            path: first.exact_text().to_string(),
            msg,
        })
    }
}

enum Waited {
    Done(io::Result<Option<PathBuf>>),
    // The wait ended first. True when the worker had already begun its change, which then finishes on its own.
    Silent(bool),
    Cancelled,
}

// The worker holds the record's lock until it ends, so no later look takes a record whose worker is still out.
fn settle_within(saved: Saved, file: File, record: PathBuf, cancel: &AtomicBool) -> Waited {
    let gate = Arc::new(Gate::default());
    let (tx, rx) = std::sync::mpsc::channel();
    let shared = Arc::clone(&gate);
    std::thread::spawn(move || {
        let settled = saved.settle(&shared);
        if settled.is_ok() {
            let _ = fs::remove_file(record);
        }
        drop(file);
        let _ = tx.send(settled);
    });
    let started = Instant::now();
    loop {
        match rx.recv_timeout(POLL) {
            Ok(settled) => return Waited::Done(settled),
            Err(RecvTimeoutError::Disconnected) => {
                return Waited::Done(Err(io::Error::other(
                    "the recovery stopped without answering",
                )))
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        let cancelled = cancel.load(Ordering::Acquire);
        if !cancelled && started.elapsed() < CALL_DEADLINE {
            continue;
        }
        if gate.give_up() {
            return if cancelled {
                Waited::Cancelled
            } else {
                Waited::Silent(false)
            };
        }
        if started.elapsed() >= 2 * CALL_DEADLINE {
            return Waited::Silent(true);
        }
    }
}

pub(crate) fn recover(cancel: &AtomicBool) -> Recovered {
    let mut found = Recovered::default();
    if cfg!(test) {
        return found;
    }
    let Some(root) = root() else { return found };
    if let Err(error) = scan(&root, cancel, &mut found) {
        eprintln!(
            "flea: could not scan copy undo recovery at {}: {error}",
            root.display()
        );
    }
    found
}

fn scan(root: &Path, cancel: &AtomicBool, found: &mut Recovered) -> io::Result<()> {
    let dir = match owner_dir(root) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        result => result?,
    };
    let held = held_path(&dir);
    let mounts = mount_table().ok();
    let mut silent: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(&held)?.flatten() {
        if !entry.file_name().as_bytes().starts_with(PREFIX.as_bytes()) {
            continue;
        }
        let path = held.join(entry.file_name());
        let Some(file) = open_record(&dir, &path) else {
            continue;
        };
        let kept = |at: &Path, error: &io::Error| {
            let error = from_io("undo", &at.exact_text(), error);
            eprintln!(
                "flea: copy undo recovery kept {}: {}",
                error.path, error.msg
            );
        };
        let saved = match Saved::read(&file) {
            Ok(saved) => saved,
            Err(error) => {
                kept(&root.join(entry.file_name()), &error);
                continue;
            }
        };
        let at = saved.at().to_path_buf();
        let mount = mounts.as_ref().map_or_else(
            || PathBuf::from("/"),
            |table| mount_key_plain_in(&at, table),
        );
        if silent.contains(&mount) {
            continue;
        }
        let stopped = |msg: String| {
            Some(FleaError {
                where_: "undo".into(),
                path: at.exact_text().to_string(),
                msg,
            })
        };
        match settle_within(saved, file, path, cancel) {
            Waited::Done(Ok(restored)) => found.restored.extend(restored),
            Waited::Done(Err(error)) => kept(&at, &error),
            Waited::Silent(begun) => {
                let what = if begun {
                    "is still being put back"
                } else {
                    "stays in its private folder"
                };
                found.stopped = stopped(format!(
                    "{} is not responding, so an item from an interrupted copy undo {what}",
                    mount.display()
                ));
                silent.push(mount);
            }
            Waited::Cancelled => {
                found.stopped = stopped("cancelled while an item from an interrupted copy undo was still to be put back".into());
                break;
            }
        }
    }
    Ok(())
}
