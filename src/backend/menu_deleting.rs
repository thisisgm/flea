//! A confirmed delete runs on its own thread under its own cancellation, so another menu neither stops it nor waits for it.
use super::*;
use crate::backend::opsdispatch::opscope::Proof;
use crate::backend::opsreq::destdir::proved;

impl MenuActions {
    // Sample input: {"c":"menuaction","op":"delete","id":4,"token":12}; the reviewed token is taken here, before any later snapshot.
    pub(crate) fn start_delete(&self, line: String, proof: Proof) -> bool {
        let id = field_usize(&line, "id").unwrap_or(0);
        let claimed = self
            .snapshot
            .lock()
            .map_err(|_| MENU_STOPPED.to_string())
            .and_then(|mut state| {
                if id == 0 || state.id != id || state.items.is_empty() {
                    return Err(SELECTION_CHANGED.into());
                }
                let review = state.take_deletion(field_usize(&line, "token").unwrap_or(0))?;
                Ok((review, state.items.clone()))
            });
        let (review, items) = match claimed {
            Ok(claimed) => claimed,
            Err(error) => {
                proof.close();
                let line = response(&line, Err(error));
                return self.replies.send(OpMsg::MenuDeleteDone { line }).is_ok();
            }
        };
        let cancel = Cancellation::default();
        *self.deleting.lock().unwrap() = (id, cancel.clone());
        let (completed, output) = (Arc::clone(&self.restoration), self.replies.clone());
        std::thread::spawn(move || {
            let run = || {
                let recovery = crate::backend::trashdelete::recovery_root()?;
                proved::steady()?;
                review.delete(&recovery, &cancel).or_else(|error| {
                    Ok(format!(r#""stale":true,"error":"{}""#, escape(&error)))
                })
            };
            let run = || proved::by_name(proof, Default::default(), |_| run());
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                .unwrap_or_else(|_| Err(remote::stopped_error()));
            if let Ok(mut done) = completed.lock() {
                *done = (id, items);
            }
            let line = response(&line, result);
            let _ = output.send(OpMsg::MenuDeleteDone { line });
        });
        true
    }

    // Only a close that names the delete's own menu stops it.
    pub(super) fn cancel_delete(&self, id: usize) {
        let deleting = self.deleting.lock().unwrap();
        if id != 0 && deleting.0 == id {
            deleting.1.next();
        }
    }
}

#[cfg(test)]
#[path = "menu_deleting_tests.rs"]
mod tests;
