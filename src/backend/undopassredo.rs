// Redo of the newest undone entry, over the session's own journal or the shared one.
use super::{err, Journal, Reached};
use crate::backend::redo::Ran;
use crate::backend::undo::list;
use crate::error::FleaError;

impl Journal {
    pub fn redo_info(&mut self) -> Result<(String, usize), FleaError> {
        self.retry_pending();
        if self.has_pending() {
            return Err(err("the undo history is busy; try again"));
        }
        if let Some(shared) = self.shared.clone() {
            let info = crate::backend::undoshare::redo_info(&shared);
            self.prune();
            return info;
        }
        match self.redo.last() {
            Some(Ok(replay)) => Ok((replay.op().to_string(), replay.len())),
            Some(Err(error)) => Err(FleaError {
                where_: "redo".into(),
                path: error.path.clone(),
                msg: error.msg.clone(),
            }),
            None => Err(FleaError {
                where_: "redo".into(),
                path: String::new(),
                msg: "there is nothing to redo".into(),
            }),
        }
    }

    pub fn redo(
        &mut self,
        id: usize,
        cancel: &std::sync::atomic::AtomicBool,
        tx: &std::sync::mpsc::Sender<crate::backend::opsreq::OpMsg>,
    ) -> Result<String, FleaError> {
        self.retry_pending();
        if self.has_pending() {
            return Err(err("the undo history is busy; try again"));
        }
        self.revision = self.revision.wrapping_add(1);
        self.recorded = None;
        self.last_touched = Reached::default();
        let lists = self.hold_lists();
        if self.shared.is_some() {
            let (result, touched) = crate::backend::undoshare::redo_newest(
                &mut self.shared,
                lists.as_ref().map(list::ListHold::dir_fd),
                id,
                cancel,
                tx,
            );
            self.last_touched = touched;
            list::unpark(&self.last_touched.lists);
            self.prune();
            drop(lists);
            self.sweep_lists();
            return result;
        }
        let replay = self.redo.pop().ok_or_else(|| FleaError {
            where_: "redo".into(),
            path: String::new(),
            msg: "there is nothing to redo".into(),
        })??;
        let Ran {
            entry,
            changes,
            recreated,
            hardlinks,
            result,
            left,
            ..
        } = replay.run(id, cancel, tx);
        self.rebase_redone(&changes, &recreated, &hardlinks, result.is_err());
        self.last_touched = Reached {
            left,
            ..Reached::of(&entry.steps)
        };
        let made = list::nonces(&entry.steps);
        if !entry.steps.is_empty() {
            self.entries.push(entry);
        }
        if result.is_err() {
            self.redo.clear();
        }
        self.release_lists(&made);
        result
    }
}
