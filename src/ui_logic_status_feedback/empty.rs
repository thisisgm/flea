//! The empty folder's hero on a caller's millisecond clock. Captions loop while shown; the QML front end is not the reference.

/// The rotating beats in order, the catalog's own keys; each appearance starts with the first and the loop runs while shown.
pub const PHRASES: [&str; 4] = [
    "pane.empty.initial",
    "pane.empty.beat_one",
    "pane.empty.beat_two",
    "pane.empty.rest",
];
/// The OEM phrase timer's interval.
pub const ROTATE_MS: u64 = 2800;
/// The mark's draw: a hold before the stroke, then the stroke itself.
pub const DRAW_DELAY_MS: u64 = 200;
pub const DRAW_MS: u64 = 1800;

/// What one frame of the hero draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub phrase: usize,
    pub opacity: f32,
    pub offset: f32,
    pub caption: f32,
    pub mark_opacity: f32,
    /// How much of the spiral's length the mark has drawn, 0 to 1.
    pub mark_drawn: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Rotation {
    index: usize,
    beats: usize,
    visible: bool,
    reduced: bool,
    held: bool,
    shown_at: u64,
    mark_at: Option<u64>,
}

fn mark_progress(now: u64, from: u64, length: u64) -> f32 {
    super::out_cubic(((now.saturating_sub(from)) as f32 / length as f32).min(1.))
}

impl Rotation {
    pub fn index(&self) -> usize {
        self.index
    }
    pub fn beats(&self) -> usize {
        self.beats
    }
    pub fn visible(&self) -> bool {
        self.visible
    }
    /// Restart the captions and optionally replay the decorative mark.
    pub fn show(&mut self, now: u64, replay_mark: bool) {
        self.visible = true;
        self.index = 0;
        self.beats = 0;
        self.shown_at = now;
        if replay_mark {
            self.replay(now);
        } else {
            self.mark_at = None;
        }
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.beats = 0;
        self.mark_at = None;
    }

    /// Reduced motion pauses the rotation and settles the mark.
    pub fn set_reduced(&mut self, reduced: bool, now: u64) {
        self.reduced = reduced;
        if reduced {
            self.mark_at = None;
        } else if self.visible {
            // The next beat waits one full interval after motion resumes.
            self.shown_at = now.saturating_sub(ROTATE_MS * self.beats as u64);
        }
    }

    /// Rotate empty folder messages unticked holds the first phrase with no beat; ticked again it starts over.
    pub fn set_held(&mut self, held: bool, now: u64) {
        if self.held == held {
            return;
        }
        self.held = held;
        self.index = 0;
        self.beats = 0;
        self.shown_at = now;
    }

    pub fn held(&self) -> bool {
        self.held
    }

    fn replay(&mut self, now: u64) {
        self.mark_at = (!self.reduced).then_some(now);
    }

    fn next_beat(&self) -> Option<u64> {
        (self.visible && !self.reduced && !self.held)
            .then(|| self.shown_at + ROTATE_MS * (self.beats as u64 + 1))
    }

    /// Advance the caption immediately at each beat.
    pub fn advance(&mut self, now: u64) {
        while let Some(at) = self.next_beat().filter(|&at| at <= now) {
            self.beats += 1;
            self.index = (self.index + 1) % PHRASES.len();
            self.replay(at);
        }
        if self
            .mark_at
            .is_some_and(|at| now >= at + DRAW_DELAY_MS + DRAW_MS)
        {
            self.mark_at = None;
        }
    }

    pub fn frame(&self, now: u64) -> Frame {
        let mark_drawn = self
            .mark_at
            .map_or(1., |at| mark_progress(now, at + DRAW_DELAY_MS, DRAW_MS));
        Frame {
            phrase: self.index,
            opacity: 1.,
            offset: 0.,
            caption: 1.,
            mark_opacity: 1.,
            mark_drawn,
        }
    }

    pub fn mark_settled(&self) -> bool {
        self.mark_at.is_none()
    }

    pub fn animating(&self) -> bool {
        self.visible && self.mark_at.is_some()
    }

    /// No animation is active now; a visible hero still schedules its next beat unless motion is reduced.
    pub fn at_rest(&self) -> bool {
        self.reduced || !self.animating()
    }

    /// When the next beat lands, for a timer; None while hidden, held or motion is reduced.
    pub fn next_deadline(&self) -> Option<u64> {
        self.next_beat()
    }
}
