// The menu worker's pending work, one snapshot and one request: it bounds repeated activation while a registry query runs.
use super::listing::GioMeta;
use super::menu_actions::remote::MountSnap;
use super::trashmanifest::Cancellation;
use crate::json::{field_str, field_usize};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Clone, Default)]
pub(crate) struct Listed {
    pub dev: Option<u64>,
    pub items: Vec<Option<GioMeta>>,
    pub cursor: Option<GioMeta>,
}

pub(super) type MenuJob = (String, Vec<String>, Option<String>, Listed, Cancellation, Option<MountSnap>);

// What became of a sent job; a displaced or refused job is handed back so its caller can answer it.
pub(super) enum Sent {
    Queued,
    // The older snapshot, and the request that waited behind it.
    Displaced(MenuJob, Option<MenuJob>),
    Busy(MenuJob),
    Closed(MenuJob),
}

// Only a pending snapshot yields to a newer one, and the request waiting behind it goes with it; no other queued work is dropped.
fn supersedeable(line: &str) -> bool {
    matches!(field_str(line, "op").as_deref(), Some("snapshot"))
}

// A request waits behind its own menu's pending snapshot. A delete never does: its token comes from a later review.
fn follows(line: &str, snapshot: &str) -> bool {
    field_usize(line, "id") == field_usize(snapshot, "id") && field_str(line, "op").as_deref() != Some("delete")
}

#[derive(Default)]
pub(super) struct MenuSlot {
    state: Mutex<MenuSlotState>,
    wake: Condvar,
}

#[derive(Default)]
struct MenuSlotState {
    // Taken before `job`, which then came from the same menu and reads what this one captures.
    snapshot: Option<MenuJob>,
    job: Option<MenuJob>,
    closed: bool,
}

impl MenuSlot {
    pub(super) fn send(&self, job: MenuJob) -> Sent {
        let mut state = self.state.lock().unwrap();
        if state.closed {
            return Sent::Closed(job);
        }
        let sent = match (state.snapshot.take(), supersedeable(&job.0)) {
            (Some(older), true) => {
                state.snapshot = Some(job);
                Sent::Displaced(older, state.job.take())
            }
            (pending, newer) => {
                let refused = state.job.is_some() || pending.as_ref().is_some_and(|snapshot| !follows(&job.0, &snapshot.0));
                state.snapshot = pending;
                if refused {
                    return Sent::Busy(job);
                }
                let place = if newer { &mut state.snapshot } else { &mut state.job };
                *place = Some(job);
                Sent::Queued
            }
        };
        self.wake.notify_one();
        sent
    }
    pub(super) fn take(&self) -> Option<MenuJob> {
        let mut state = self.state.lock().unwrap();
        loop {
            if state.closed {
                return None;
            }
            if let Some(job) = state.snapshot.take().or_else(|| state.job.take()) {
                return Some(job);
            }
            state = self.wake.wait(state).unwrap();
        }
    }
    pub(super) fn close(&self) {
        let mut state = self.state.lock().unwrap();
        state.closed = true;
        self.wake.notify_all();
    }
}

// Held by the worker, so a worker that returns or panics closes the slot and later sends are refused.
pub(super) struct CloseOnExit(pub(super) Arc<MenuSlot>);

impl Drop for CloseOnExit {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(id: usize) -> MenuJob {
        request("snapshot", id)
    }

    fn request(op: &str, id: usize) -> MenuJob {
        (format!(r#"{{"c":"menuaction","op":"{}","id":{}}}"#, op, id), Vec::new(), None, Listed::default(), Cancellation::default(), None)
    }

    fn taken(slot: &MenuSlot) -> Option<(Option<String>, Option<usize>)> {
        slot.take().map(|job| (field_str(&job.0, "op"), field_usize(&job.0, "id")))
    }

    #[test]
    fn a_request_waits_behind_the_snapshot_of_its_own_menu() {
        let slot = MenuSlot::default();
        assert!(matches!(slot.send(snapshot(8)), Sent::Queued));
        assert!(matches!(slot.send(request("validate", 7)), Sent::Busy(_)), "an older menu's request has no snapshot to wait for");
        assert!(matches!(slot.send(request("delete", 8)), Sent::Busy(_)), "a delete names a review this snapshot has not had");
        assert!(matches!(slot.send(request("validate", 8)), Sent::Queued), "its own snapshot is not a request still running");
        assert!(matches!(slot.send(request("validate", 8)), Sent::Busy(_)), "only one request waits");
        assert_eq!(taken(&slot), Some((Some("snapshot".into()), Some(8))));
        assert_eq!(taken(&slot), Some((Some("validate".into()), Some(8))));
    }

    #[test]
    fn a_newer_snapshot_hands_back_the_older_one_and_what_waited_behind_it() {
        let slot = MenuSlot::default();
        assert!(matches!(slot.send(snapshot(8)), Sent::Queued));
        assert!(matches!(slot.send(request("validate", 8)), Sent::Queued));
        let sent = slot.send(snapshot(9));
        assert!(matches!(&sent, Sent::Displaced(older, Some(waited)) if older.0.contains("snapshot") && waited.0.contains("validate")));
        assert!(matches!(slot.send(request("validate", 9)), Sent::Queued));
        assert_eq!(taken(&slot), Some((Some("snapshot".into()), Some(9))));
        assert_eq!(taken(&slot), Some((Some("validate".into()), Some(9))));
    }

    #[test]
    fn a_worker_that_panics_closes_the_slot() {
        let slot = Arc::new(MenuSlot::default());
        let held = Arc::clone(&slot);
        let worker = std::thread::spawn(move || {
            let _close = CloseOnExit(held);
            panic!("the menu worker died");
        });
        assert!(worker.join().is_err());
        assert!(matches!(slot.send(snapshot(1)), Sent::Closed(_)), "a send after the worker died must be refused, never queued unanswered");
    }
}
