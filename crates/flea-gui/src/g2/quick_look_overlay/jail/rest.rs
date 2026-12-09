//! The rest of an animation after its lead: one thread per lead copies the chunks as they land, for the Sharp request that follows.
use super::answer::{receive, Heard};
use super::client::Answered;
use gpui::RenderImage;
use std::os::fd::OwnedFd;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

// How often a waiting Sharp request looks at whether it is still wanted.
const SLICE: Duration = Duration::from_millis(20);
// How often a finished rest nobody has claimed looks at whether its lead is still shown.
const HELD_SLICE: Duration = Duration::from_millis(250);
// Leads followed at once: a few, so pictures shown together on different surfaces each keep theirs.
const KEPT: usize = 4;

enum State {
    Coming,
    Done(Option<Arc<RenderImage>>),
}

struct Rest {
    key: Answered,
    lead: Weak<RenderImage>,
    state: Mutex<State>,
    landed: Condvar,
}

static RESTS: Mutex<Vec<Arc<Rest>>> = Mutex::new(Vec::new());

/// Copies the rest of `lead`'s animation off `socket` while the window shows the lead; a lead let go ends the job.
pub(super) fn follow(key: Answered, lead: &Arc<RenderImage>, socket: OwnedFd, target: (u32, u32)) {
    let rest = Arc::new(Rest {
        key,
        lead: Arc::downgrade(lead),
        state: Mutex::new(State::Coming),
        landed: Condvar::new(),
    });
    if let Ok(mut rests) = RESTS.lock() {
        rests.retain(|kept| kept.key != key && kept.lead.strong_count() > 0);
        if rests.len() == KEPT {
            rests.remove(0);
        }
        rests.push(rest.clone());
    }
    let started = std::thread::Builder::new()
        .name("flea-preview-rest".into())
        .spawn(move || {
            let lead = rest.lead.clone();
            let heard = receive(&socket, target, &|| lead.strong_count() > 0, false);
            // Dropping the socket before the verdict ends a child still decoding for a lead nobody shows.
            drop(socket);
            let whole = match heard {
                Ok(Heard::Whole(image, _)) => Some(image),
                _ => None,
            };
            if let Ok(mut state) = rest.state.lock() {
                *state = State::Done(whole);
            }
            rest.landed.notify_all();
            // A whole nobody claims goes with its lead, or when a newer rest takes its place, not at the next decode.
            while unclaimed(&rest) {
                if rest.lead.strong_count() == 0 || Arc::strong_count(&rest) == 1 {
                    if let Ok(mut rests) = RESTS.lock() {
                        rests.retain(|kept| !Arc::ptr_eq(kept, &rest));
                    }
                    if let Ok(mut state) = rest.state.lock() {
                        *state = State::Done(None);
                    }
                    break;
                }
                std::thread::sleep(HELD_SLICE);
            }
        });
    if started.is_err() {
        drop_key(key);
    }
}

/// The whole animation behind a lead the window still shows, waiting for it while `current` holds; None to decode anew.
pub(super) fn claim(key: Answered, current: &dyn Fn() -> bool) -> Option<Arc<RenderImage>> {
    let rest = RESTS
        .lock()
        .ok()?
        .iter()
        .find(|kept| kept.key == key && kept.lead.strong_count() > 0)?
        .clone();
    let mut state = rest.state.lock().ok()?;
    let whole = loop {
        if let State::Done(whole) = &mut *state {
            break whole.take();
        }
        if !current() || rest.lead.strong_count() == 0 {
            return None;
        }
        state = rest.landed.wait_timeout(state, SLICE).ok()?.0;
    };
    drop(state);
    drop_key(key);
    whole
}

fn unclaimed(rest: &Rest) -> bool {
    rest.state
        .lock()
        .is_ok_and(|state| matches!(*state, State::Done(Some(_))))
}

fn drop_key(key: Answered) {
    if let Ok(mut rests) = RESTS.lock() {
        rests.retain(|kept| kept.key != key);
    }
}

/// Lets go of every rest whose lead the window no longer shows, so a whole animation nobody claimed is not kept.
pub(super) fn prune() {
    if let Ok(mut rests) = RESTS.lock() {
        rests.retain(|kept| kept.lead.strong_count() > 0);
    }
}
