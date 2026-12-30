// Undo execution runs on its own worker while dependent requests stay ordered behind it.
#[path = "undoscope.rs"]
mod scope;

use scope::Active;
pub(crate) use scope::{defer_if_needed, names_rows, writes_by_path, Scope, State};

use crate::backend::iomount::internal_failure;
use crate::backend::opsreq::{op_err, renamed_line, undone_line, OpMsg};
use crate::backend::proto::error_line;
use crate::backend::renamework::Publication;
use crate::backend::undo::leafclaim::recovery;
use crate::backend::undo::{ClaimedUndo, Entry, Journal, UndoFailure, UndoToken};
use flea::bytename::ExactText as _;
use std::io::Write;
use std::path::Path;
use std::thread;

use super::{forget_pending, pending_busy, Ops};

fn ready(out: &mut impl Write, ops: &mut Ops) -> bool {
    if ops.live.running().is_some() || ops.jobs.unfinished() > 0 {
        let e = op_err("undo", "", "an operation is already running");
        writeln!(out, "{}", error_line(&e)).ok();
        out.flush().ok();
        return false;
    }
    !pending_busy(out, ops, "undo")
}

fn claim(
    out: &mut impl Write,
    ops: &mut Ops,
    id: usize,
    token: &Option<UndoToken>,
) -> Option<(Journal, ClaimedUndo)> {
    let claimed = match ops.journal.claim_undo_entry(token.as_ref()) {
        Ok(claimed) => claimed,
        Err(error) => {
            writeln!(out, "{}", error_line(&error)).ok();
            out.flush().ok();
            return None;
        }
    };
    let scope = Scope::of_steps(&claimed.entry.steps);
    ops.undo.active = Some(Active { id, scope });
    // Keep a deferred placeholder while the worker owns the journal so concurrent arrivals queue.
    let mut placeholder = Journal::new();
    placeholder.deferred = Some(Vec::new());
    let journal = std::mem::replace(&mut *ops.journal, placeholder);
    Some((journal, claimed))
}

pub(crate) fn start(out: &mut impl Write, ops: &mut Ops, token: Option<UndoToken>) -> bool {
    if !ready(out, ops) {
        return false;
    }
    let (id, cancel) = ops.claim_transfer();
    if cfg!(test) {
        return start_reverse(out, ops, id, token);
    }
    // Queue dependent requests until recovery lands. Claim the newest history entry only after recovery finishes.
    ops.undo.active = Some(Active { id, scope: Scope::default() });
    let tx = ops.tx.clone();
    thread::spawn(move || {
        let later = tx.clone();
        let late: recovery::Late = std::sync::Arc::new(move |found| {
            let _ = later.send(OpMsg::UndoRecovered { id, token: None, found });
        });
        let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| recovery::recover(&cancel, &late)))
            .unwrap_or_else(|_| recovery::Recovered::stopped(internal_failure("undo", Path::new(""))));
        let _ = tx.send(OpMsg::UndoRecovered { id, token, found });
    });
    true
}

pub(crate) fn recovered(
    out: &mut impl Write,
    ops: &mut Ops,
    id: usize,
    token: Option<UndoToken>,
    found: recovery::Recovered,
) {
    // Its undo answered long ago and another may be running. The loop has patched the search index by now.
    if found.late {
        return;
    }
    if let Some(error) = found.report() {
        writeln!(out, "{}", error_line(&error)).ok();
        ops.live.finished_if(id);
        ops.undo.finish(id);
    } else {
        start_reverse(out, ops, id, token);
    }
}

fn start_reverse(out: &mut impl Write, ops: &mut Ops, id: usize, token: Option<UndoToken>) -> bool {
    let Some((mut journal, claimed)) = claim(out, ops, id, &token) else {
        ops.live.finished_if(id);
        ops.undo.finish(id);
        return false;
    };
    let invalidate_jobs = token.is_some();
    #[cfg(test)]
    let hold = ops.undo.hold.pop_front();
    #[cfg(test)]
    let panic_now = std::mem::take(&mut ops.undo.panic_next);
    let tx = ops.tx.clone();
    thread::spawn(move || {
        #[cfg(test)]
        if let Some((entered, release)) = hold {
            let _ = entered.send(());
            let _ = release.recv();
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            #[cfg(test)]
            if panic_now {
                panic!("injected undo worker panic");
            }
            journal.reverse_claimed(claimed)
        }))
        .unwrap_or_else(|_| {
            Err(internal_failure("undo", Path::new("")).into())
        });
        let touched = journal.take_last_touched();
        let _ = tx.send(OpMsg::UndoDone {
            id,
            journal: Box::new(journal),
            result,
            touched,
            invalidate_jobs,
        });
    });
    true
}

pub(crate) fn land(
    out: &mut impl Write,
    ops: &mut Ops,
    id: usize,
    journal: Journal,
    result: Result<String, UndoFailure>,
    invalidate_jobs: bool,
) {
    let queued = ops.journal.deferred.take().unwrap_or_default();
    *ops.journal = journal;
    ops.live.finished_if(id);
    ops.undo.finish(id);
    for command in queued {
        match command {
            Publication::Push(entry) => ops.journal.push(entry),
            Publication::Reserve(res_id) => ops.journal.reserve(res_id),
            Publication::Fill(res_id, entry) => ops.journal.fill(res_id, entry),
            Publication::Release => ops.journal.release_held(),
            Publication::Rename(res_id, outcome) => {
                let steps = outcome
                    .as_ref()
                    .map(|(_, steps)| steps.clone())
                    .unwrap_or_default();
                ops.journal.fill(
                    res_id,
                    Entry {
                        op: "rename".into(),
                        steps,
                    },
                );
                match outcome {
                    Ok((path, _)) => {
                        writeln!(out, "{}", renamed_line(true, &path.exact_text())).ok();
                    }
                    Err(error) => {
                        writeln!(out, "{}", error_line(&error)).ok();
                    }
                }
                forget_pending(ops, res_id);
            }
        }
    }
    match result {
        Ok(op) => writeln!(out, "{}", undone_line(&op, true)).ok(),
        Err(failure) => writeln!(out, "{}", undo_error_line(&failure)).ok(),
    };
    if invalidate_jobs {
        ops.jobs.invalidate_undo(out);
    }
    out.flush().ok();
}

// Keep the ordinary error fields readable by clients that do not know about Undo progress.
fn undo_error_line(failure: &UndoFailure) -> String {
    let mut line = error_line(&failure.error);
    let flea::protocol::UndoProgress { retry, completed, total } = failure.progress;
    if retry || completed != 0 {
        use std::fmt::Write as _;
        line.pop();
        let _ = write!(line, r#","undo":{{"retry":{retry},"completed":{completed},"total":{total}}}}}"#);
    }
    line
}

// Dispatch unit tests run on the calling thread so thread-local fault hooks (e.g. test trash root) apply.
#[cfg(test)]
pub(crate) fn test_sync(
    out: &mut impl Write,
    ops: &mut Ops,
    token: Option<UndoToken>,
) -> crate::backend::undo::Reached {
    if !ready(out, ops) {
        return Default::default();
    }
    let (id, _cancel) = ops.claim_transfer();
    let Some((mut journal, claimed)) = claim(out, ops, id, &token) else {
        ops.live.finished_if(id);
        return Default::default();
    };
    let invalidate_jobs = token.is_some();
    let result = journal.reverse_claimed(claimed);
    let touched = journal.take_last_touched();
    let reached = crate::backend::undo::Reached {
        dirs: touched.dirs.clone(),
        tags: touched.tags.clone(),
        left: touched.left.clone(),
        lists: touched.lists.clone(),
    };
    super::report_op(
        out,
        ops,
        OpMsg::UndoDone {
            id,
            journal: Box::new(journal),
            result,
            touched,
            invalidate_jobs,
        },
    );
    reached
}
