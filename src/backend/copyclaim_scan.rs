// Reads the saved records before an undo and puts back what each one names, waiting a bounded time on every mount.
use super::{root, Gate, Saved};
use crate::backend::copyfile::held_path;
use crate::backend::iomount::{mount_key_plain_in, mount_table, CALL_DEADLINE};
use crate::error::{from_io, FleaError};
use flea::bytename::ExactText as _;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc::RecvTimeoutError, Arc};
use std::time::{Duration, Instant};

// How often a wait looks at its cancel flag.
const POLL: Duration = Duration::from_millis(25);

// How many workers may be out at once, over every undo of this process.
const MAX_IN_FLIGHT: usize = 4;
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

// A worker holds its slot until it ends, so undo after undo cannot pile up threads on a drive that stopped answering.
struct Slot;

impl Slot {
    fn take() -> Option<Self> {
        IN_FLIGHT
            .try_update(Ordering::AcqRel, Ordering::Acquire, |out| (out < MAX_IN_FLIGHT).then_some(out + 1))
            .ok()
            .map(|_| Self)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
    }
}

// What one look at the saved records did: every item that is back, and why the look ended early.
#[derive(Debug, Default)]
pub(crate) struct Recovered {
    pub(crate) restored: Vec<PathBuf>,
    pub(crate) stopped: Option<FleaError>,
    // Records left as they are for a later undo, because the drive they need is silent or every worker is out.
    pub(crate) silent: usize,
    // An item that went back after its undo had already answered, so only the search index still has to hear of it.
    pub(crate) late: bool,
}

// Told of an item that a worker put back after nobody waited for it any more.
pub(crate) type Late = Arc<dyn Fn(Recovered) + Send + Sync>;

impl Recovered {
    pub(crate) fn stopped(error: FleaError) -> Self {
        Self {
            stopped: Some(error),
            ..Self::default()
        }
    }

    // The one line this undo answers with instead of reversing the newest entry, or None when there was nothing to say.
    pub(crate) fn report(&self) -> Option<FleaError> {
        let Some(first) = self.restored.first() else {
            let mut stopped = self.stopped.clone()?;
            stopped.msg.push_str(&self.waiting());
            return Some(stopped);
        };
        let mut msg = match self.restored.len() {
            1 => "restored an item from an interrupted copy undo".to_string(),
            n => format!("restored {n} items from interrupted copy undos"),
        };
        if let Some(stopped) = &self.stopped {
            msg = format!("{msg}; {}", stopped.msg);
        }
        msg.push_str(&self.waiting());
        Some(FleaError {
            where_: "undo".into(),
            path: first.exact_text().to_string(),
            msg,
        })
    }

    // Records that only wait are no reason to refuse an undo, so alone they reach the log and not the reply.
    fn waiting(&self) -> String {
        match self.silent {
            0 => String::new(),
            1 => "; 1 more item waits for a later undo".into(),
            n => format!("; {n} more items wait for a later undo"),
        }
    }
}

enum Waited {
    Done(io::Result<Option<PathBuf>>),
    // The wait ended first. True when the worker had already begun its change, which then finishes on its own.
    Silent(bool),
    Cancelled(bool),
}

// One saved record and all its worker needs once nobody waits for it: its own hold on the folder, and the locked file,
// and its slot among the workers.
struct Held {
    dir: Arc<File>,
    name: OsString,
    _lock: File,
    _slot: Slot,
}

fn kept(at: &Path, error: &io::Error) {
    let error = from_io("undo", &at.exact_text(), error);
    eprintln!("flea: copy undo recovery kept {}: {}", error.path, error.msg);
}

// The worker holds the record's lock until it ends, so no later look takes a record whose worker is still out.
fn settle_within(saved: Saved, held: Held, cancel: &AtomicBool, late: &Late) -> Waited {
    let gate = Arc::new(Gate::default());
    let (tx, rx) = std::sync::mpsc::channel();
    let (shared, late) = (Arc::clone(&gate), Arc::clone(late));
    std::thread::spawn(move || {
        let at = saved.at().to_path_buf();
        let settled = saved.settle(&shared);
        if settled.is_ok() {
            let _ = fs::remove_file(held_path(&held.dir).join(&held.name));
        }
        drop(held);
        if shared.finish() {
            let _ = tx.send(settled);
            return;
        }
        match settled {
            Ok(Some(path)) => late(Recovered { restored: vec![path], late: true, ..Default::default() }),
            // The gate turned this worker away, so the record stays for the next undo as the reply already said.
            Err(error) if error.kind() == ErrorKind::TimedOut => {}
            Err(error) => kept(&at, &error),
            Ok(None) => {}
        }
    });
    let started = Instant::now();
    loop {
        let left = CALL_DEADLINE.saturating_sub(started.elapsed());
        match rx.recv_timeout(POLL.min(left)) {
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
        // None means the answer is on its way, so the next turn takes it.
        match gate.give_up() {
            Some(begun) if cancelled => return Waited::Cancelled(begun),
            Some(begun) => return Waited::Silent(begun),
            None => {}
        }
    }
}

pub(crate) fn recover(cancel: &AtomicBool, late: &Late) -> Recovered {
    let mut found = Recovered::default();
    if cfg!(test) {
        return found;
    }
    let Some(root) = root() else { return found };
    if let Err(error) = scan(&root, cancel, late, &mut found) {
        eprintln!(
            "flea: could not scan copy undo recovery at {}: {error}",
            root.display()
        );
    }
    found
}

fn scan(root: &Path, cancel: &AtomicBool, late: &Late, found: &mut Recovered) -> io::Result<()> {
    let mounts = mount_table().ok();
    let mount_of = |at: &Path| mounts.as_ref().map_or_else(|| PathBuf::from("/"), |table| mount_key_plain_in(at, table));
    let refusal = |at: &Path, msg: String| Some(FleaError { where_: "undo".into(), path: at.exact_text().to_string(), msg });
    let failed = |at: &Path, what: &str, error: &io::Error| refusal(at, format!("{what}: {}", from_io("undo", "", error).msg));
    let mut silent: Vec<PathBuf> = Vec::new();
    let (mut look, mut left) = (Look::new(root), 0);
    loop {
        let entry = match look.next(cancel) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) if not_ours(&e) => return Err(e),
            // Records may be there, so an older entry has to wait for them.
            Err(e) => {
                found.stopped = failed(root, "could not look for interrupted copy undos", &e);
                break;
            }
            Ok(Looked::End) => break,
            Ok(Looked::Read(entry)) => *entry,
            Ok(Looked::Unopened(name, error)) => {
                found.stopped = failed(&root.join(name), "could not open the record of an interrupted copy undo", &error);
                continue;
            }
            // The history is on this drive as well, so going on to it would wait for the drive without end.
            Ok(Looked::Silent) => {
                let mount = mount_of(root);
                found.stopped = refusal(root, format!("{} is not responding, so undo could not finish looking for interrupted copy undos", mount.display()));
                found.silent += left;
                break;
            }
            Ok(Looked::Cancelled) => {
                found.stopped = refusal(root, "cancelled while looking for interrupted copy undos".into());
                break;
            }
            Ok(Looked::Busy) => {
                eprintln!("flea: copy undo recovery left the records at {} for a later undo, every worker is out", root.display());
                found.silent += left;
                break;
            }
        };
        left = entry.left;
        let saved = match entry.saved {
            Ok(saved) => saved,
            Err(error) => {
                kept(&root.join(&entry.held.name), &error);
                continue;
            }
        };
        let at = saved.at().to_path_buf();
        let mount = mount_of(&at);
        if silent.contains(&mount) {
            found.silent += 1;
            continue;
        }
        match settle_within(saved, entry.held, cancel, late) {
            Waited::Done(Ok(restored)) => found.restored.extend(restored),
            // This process has no room to put it back now, and the next undo may have it.
            Waited::Done(Err(error)) if exhausted(&error) => {
                found.stopped = failed(&at, "could not put back an item from an interrupted copy undo", &error);
            }
            Waited::Done(Err(error)) => kept(&at, &error),
            Waited::Silent(begun) => {
                let what = if begun {
                    "is still being put back"
                } else {
                    "stays in its private folder"
                };
                found.stopped = refusal(&at, format!(
                    "{} is not responding, so an item from an interrupted copy undo {what}",
                    mount.display()
                ));
                silent.push(mount);
            }
            Waited::Cancelled(begun) => {
                let what = if begun { "is still being put back" } else { "was still to be put back" };
                found.stopped = refusal(&at, format!("cancelled while an item from an interrupted copy undo {what}"));
                break;
            }
        }
    }
    if found.silent > 0 {
        eprintln!("flea: copy undo recovery left {} records at {} for a later undo", found.silent, root.display());
    }
    Ok(())
}

// A folder that others can write to, or something else at its name, holds no record to trust. It costs no undo.
fn not_ours(error: &io::Error) -> bool {
    match error.raw_os_error() {
        None => error.kind() == ErrorKind::PermissionDenied,
        Some(code) => matches!(code, libc::ENOTDIR | libc::ELOOP),
    }
}

fn exhausted(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EMFILE | libc::ENFILE | libc::ENOMEM))
}

#[path = "copyclaim_look.rs"]
mod look;
use look::{Look, Looked};

#[cfg(test)]
#[path = "copyclaim_scan_tests.rs"]
mod tests;
