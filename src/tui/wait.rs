use super::{graphics::Graphics, model::Model};
use std::time::{Duration, Instant};

pub(super) const INPUT_TIMEOUT: Duration = Duration::from_millis(100);
const WORK_POLL: Duration = Duration::from_millis(100);

// An explicit override also caps idle waits for tests/tui-wake.sh.
pub(super) fn input_override() -> Option<Duration> {
    let ms: u64 = std::env::var("FLEA_TUI_INPUT_TIMEOUT_MS")
        .ok()?
        .parse()
        .ok()?;
    (ms > 0).then(|| Duration::from_millis(ms))
}

pub(super) fn escape_due(read_nothing: bool, since_input: Duration, timeout: Duration) -> bool {
    read_nothing && since_input >= timeout
}

pub(super) fn millis(wait: Duration) -> i32 {
    wait.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as i32
}

pub(super) fn cap(budget: i32, wait: Duration) -> i32 {
    let wait = millis(wait);
    if budget < 0 {
        wait
    } else {
        budget.min(wait)
    }
}

pub(super) fn poll_wait_ms(
    escape_waiting: bool,
    since_input: Duration,
    input_override: Option<Duration>,
) -> i32 {
    if escape_waiting {
        millis(
            input_override
                .unwrap_or(INPUT_TIMEOUT)
                .saturating_sub(since_input),
        )
    } else {
        input_override.map_or(-1, millis)
    }
}

pub(super) struct Wait {
    pub ms: i32,
    now: Instant,
}
impl Wait {
    pub fn new(ms: i32, now: Instant) -> Self {
        Self { ms, now }
    }

    pub fn at(&mut self, deadline: Option<Instant>) {
        if let Some(at) = deadline {
            self.ms = cap(self.ms, at.saturating_duration_since(self.now));
        }
    }

    pub fn poll_worker(&mut self) {
        self.at(Some(self.now + WORK_POLL));
    }

    pub fn caption(&mut self, model: &Model, size: (usize, usize), frame_at: Instant) {
        if !super::empty::shown(model, size.0, size.1) {
            return;
        }
        let beat = super::empty::ROTATE_MS * 1_000_000;
        let last = beat * (super::empty::PHRASES.len() as u128 - 1);
        let elapsed = frame_at
            .saturating_duration_since(model.empty_at)
            .as_nanos();
        // The last caption stays, so a settled empty folder waits on input alone.
        if elapsed >= last {
            return;
        }
        let left = Duration::from_nanos((beat - elapsed % beat) as u64);
        self.at(Some(frame_at + left));
    }

    pub fn model(
        &mut self,
        model: &Model,
        graphics: &Graphics,
        size: (usize, usize),
        prepared: Instant,
        frame_at: Instant,
    ) {
        // A chooser's reply sets quit with no key behind it, so the loop must not wait for one.
        if model.quit {
            self.at(Some(self.now));
        }
        if !model.held
            && !model.find.waiting
            && !model.find.cancelling
            && size.0 >= 12
            && size.1 > super::render::CHROME_ROWS
        {
            if model.search.is_empty() || model.searching {
                self.caption(model, size, frame_at);
            }
            if super::layout::thumb(model, super::layout::body_height(size.1), frame_at).is_some() {
                self.at(model.scrolled_at.map(|at| at + super::layout::THUMB_TIME));
            }
        }
        self.at(model.footer_deadline());
        self.at(model.relist_deadline());
        self.at(model.size_deadline(prepared));
        self.at(super::detail::retry_deadline(model));
        self.at(model.taildrop.deadline());
        self.at(model.preview_reader.held.map(|(_, until)| until));
        if model.combining.card.is_none() {
            self.at(model.preview_state.office.check_deadline());
            self.at(model
                .player
                .as_ref()
                .and_then(super::media::Player::startup_deadline));
        }
        if polling_work(model, graphics) {
            self.poll_worker();
        }
    }
}

// These workers and children have no wake descriptor. Apply the existing cadence only until their work is consumed.
fn polling_work(model: &Model, graphics: &Graphics) -> bool {
    !model.launches.is_empty()
        || model.pending_launches.running()
        || model.taildrop.loading()
        || model.completer.running()
        || model.jump.running()
        || model.places.running()
        || model.preview_reader.outstanding(model.preview_generation)
        || super::convert::running(model)
        || super::combine::preview_pending(model)
        || (model.combining.card.is_none()
            && (model.preview_state.still.running()
                || model.preview_state.office.running()
                || model.model3d.running()
                || model.pdf.as_ref().is_some_and(super::pdf::Pdf::running)
                || model
                    .player
                    .as_ref()
                    .is_some_and(|player| !player.at_rest())
                || graphics.running()))
}

#[cfg(test)]
#[path = "wait_tests.rs"]
mod tests;
