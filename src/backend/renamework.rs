// Rename work and ordered journal publication never wait on the request dispatcher.
use flea::bytename::ExactText as _;
use super::opsdispatch::undowork::Scope;
use super::opsdispatch::{forget_pending, Ops, SlowClaim};
use super::opsreq::{renamed_line, OpMsg};
use super::proto::error_line;
use super::undo::{Entry, Journal, Step};
use crate::error::FleaError;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

pub(crate) type Outcome = Result<(PathBuf, Vec<Step>), FleaError>;

// The placeholder records every journal mutation while its history belongs to the publisher.
pub(crate) enum Publication {
    Push(Entry),
    Reserve(usize),
    Fill(usize, Entry),
    Release,
    Rename(usize, Outcome),
}

pub(crate) fn start(
    ops: &mut Ops,
    path: String,
    deadline: Duration,
    work: impl FnOnce() -> Outcome + Send + 'static,
) {
    let body = super::iomount::mount_body();
    let mount = super::iomount::mount_key_nofollow(&flea::bytename::view(&path), &body);
    let failure_path = flea::bytename::exact(&path);
    let write = RemoteWrite {
        op: "rename",
        path,
        mount,
        sentence: super::iomount::SLOW_RENAME,
        deadline,
        touches: None,
    };
    let lost = move || Err(super::iomount::internal_failure("rename", &failure_path));
    spawn_remote_write(ops, write, work, lost, |id, result| OpMsg::RenameDone {
        id,
        result,
    });
}

// One write on a server: how its slow answer names it, and what waits for it.
pub(crate) struct RemoteWrite {
    pub op: &'static str,
    pub path: String,
    pub mount: PathBuf,
    pub sentence: &'static str,
    pub deadline: Duration,
    // None for a rename, which refuses later writes on its mount instead of holding them.
    pub touches: Option<Scope>,
}

// A remote write leaves the loop at once, answers slow after its deadline, and lands through ops.tx.
// Its journal entry keeps the place it was asked in, so undo order never depends on which server answers first.
pub(crate) fn spawn_remote_write<T: Send + 'static>(
    ops: &mut Ops,
    write: RemoteWrite,
    work: impl FnOnce() -> T + Send + 'static,
    on_panic: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(usize, T) -> OpMsg + Send + 'static,
) {
    let id = ops.claim_id();
    ops.journal.reserve(id);
    spawn_claimed(ops, id, write, work, on_panic, done);
}

// The same for an id its caller claimed; without a reserved place the entry is journaled when the write lands.
pub(crate) fn spawn_claimed<T: Send + 'static>(
    ops: &mut Ops,
    id: usize,
    write: RemoteWrite,
    work: impl FnOnce() -> T + Send + 'static,
    on_panic: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(usize, T) -> OpMsg + Send + 'static,
) {
    let RemoteWrite {
        op,
        path,
        mount,
        sentence,
        deadline,
        touches,
    } = write;
    if let Some(touches) = touches {
        ops.undo.begin_remote(id, touches);
    }
    ops.pending.push(SlowClaim {
        id,
        path: path.clone(),
        mount: mount.clone(),
    });
    let tx = ops.tx.clone();
    let timer = tx.clone();
    let (finished, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
            .unwrap_or_else(|_| on_panic());
        let _ = finished.send(());
        let _ = tx.send(done(id, result));
    });
    std::thread::spawn(move || {
        if wait.recv_timeout(deadline) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            let sentence = super::iomount::slow_sentence(&mount, sentence);
            let line = super::proto::slow_line(op, &path, &sentence);
            let _ = timer.send(OpMsg::RenameSlow { id, line });
        }
    });
}

impl Ops {
    // Journals a write that landed: into the place its worker reserved, or on top for one that ran inline as claim 0.
    pub(crate) fn record(&mut self, claim: usize, op: &str, steps: Vec<Step>) {
        let entry = Entry {
            op: op.to_string(),
            steps,
        };
        match claim {
            0 => self.journal.push(entry),
            _ => self.journal.fill(claim, entry),
        }
    }
}

pub(crate) fn publish(ops: &mut Ops, command: Publication) {
    if let Some(queue) = ops.journal.deferred.as_mut() {
        queue.push(command);
        return;
    }
    spawn(ops, vec![command]);
}

pub(crate) fn flush_pending(ops: &mut Ops) {
    if ops.journal.deferred.is_none() && ops.journal.has_pending() {
        spawn(ops, Vec::new());
    }
}

fn spawn(ops: &mut Ops, commands: Vec<Publication>) {
    let mut placeholder = Journal::new();
    placeholder.deferred = Some(Vec::new());
    let mut journal = std::mem::replace(&mut *ops.journal, placeholder);
    let tx = ops.tx.clone();
    std::thread::spawn(move || {
        // Entries pending before this run get one bounded attempt; an entry these commands queue already spent its own.
        let retry = journal.has_pending();
        let mut renames = Vec::new();
        for command in commands {
            match command {
                Publication::Push(entry) => journal.push(entry),
                Publication::Reserve(id) => journal.reserve(id),
                Publication::Fill(id, entry) => journal.fill(id, entry),
                Publication::Release => journal.release_held(),
                Publication::Rename(id, result) => {
                    #[cfg(test)]
                    super::renametiming::mark("journal_begin");
                    let steps = result
                        .as_ref()
                        .map(|(_, steps)| steps.clone())
                        .unwrap_or_default();
                    journal.fill(
                        id,
                        Entry {
                            op: "rename".into(),
                            steps,
                        },
                    );
                    #[cfg(test)]
                    super::renametiming::mark("journal_end");
                    renames.push((id, result));
                }
            }
        }
        if retry {
            journal.retry_pending();
        }
        let _ = tx.send(OpMsg::JournalDone {
            journal: Box::new(journal),
            renames,
        });
    });
}

pub(crate) fn published(
    out: &mut impl Write,
    ops: &mut Ops,
    journal: Journal,
    renames: Vec<(usize, Outcome)>,
) {
    let queued = ops
        .journal
        .deferred
        .take()
        .expect("only the current publisher returns its history");
    *ops.journal = journal;
    for (id, result) in renames {
        match result {
            Ok((path, _)) => {
                writeln!(out, "{}", renamed_line(true, &path.exact_text())).ok();
            }
            Err(error) => {
                writeln!(out, "{}", error_line(&error)).ok();
            }
        }
        forget_pending(ops, id);
    }
    out.flush().ok();
    #[cfg(test)]
    {
        super::renametiming::mark("reply_written");
        super::renametiming::end();
    }
    if !queued.is_empty() {
        spawn(ops, queued);
    }
}

// Existing dispatch tests consume the same asynchronous events as the real loop, including the slow notice.
#[cfg(test)]
pub(crate) fn test_request(
    out: &mut Vec<u8>,
    ops: &mut Ops,
    request: impl FnOnce(&mut Vec<u8>, &mut Ops) -> Vec<PathBuf>,
) -> Vec<PathBuf> {
    let (tx, rx) = std::sync::mpsc::channel();
    let previous = std::mem::replace(&mut ops.tx, tx.into()).clone();
    let before = ops.pending.len();
    let touched = request(out, ops);
    while ops.pending.len() > before || ops.journal.deferred.is_some() {
        let message = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("rename worker reports");
        let slow = matches!(message, OpMsg::RenameSlow { .. });
        super::opsdispatch::report_op(out, ops, message);
        if slow {
            break;
        }
    }
    ops.tx = previous.clone().into();
    std::thread::spawn(move || {
        for message in rx {
            if previous.send(message).is_err() {
                break;
            }
        }
    });
    touched
}

#[cfg(test)]
#[path = "renamework_tests.rs"]
mod tests;
