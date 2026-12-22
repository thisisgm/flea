//! The empty folder's hero on a caller's millisecond clock. Each appearance plays its captions once and then rests; the QML front end is not the reference.

/// The rotating beats in order, the catalog's own keys; each appearance starts with the first and stays on the last.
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
/// One welcome: every caption once, then the last beat's mark drawn whole. Nothing wakes after it.
pub const WELCOME_MS: u64 = ROTATE_MS * (PHRASES.len() as u64 - 1) + DRAW_DELAY_MS + DRAW_MS;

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
    /// When the window lost the focus; the clock stands still from here until it returns.
    paused_at: Option<u64>,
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
        self.restart(now, now);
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
            self.restart(now.saturating_sub(ROTATE_MS * self.beats as u64), now);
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
        self.restart(now, now);
    }

    pub fn held(&self) -> bool {
        self.held
    }

    /// An unfocused window holds the welcome where it stands; the focus back plays the rest of it.
    pub fn set_paused(&mut self, paused: bool, now: u64) {
        match (paused, self.paused_at) {
            (true, None) => self.paused_at = Some(now),
            (false, Some(at)) => {
                let away = now.saturating_sub(at);
                self.paused_at = None;
                self.shown_at += away;
                self.mark_at = self.mark_at.map(|mark| mark + away);
            }
            _ => {}
        }
    }

    pub fn paused(&self) -> bool {
        self.paused_at.is_some()
    }

    // A clock restarted while paused stays paused, from now.
    fn restart(&mut self, shown_at: u64, now: u64) {
        self.shown_at = shown_at;
        self.paused_at = self.paused_at.map(|_| now);
    }

    fn clock(&self, now: u64) -> u64 {
        self.paused_at.unwrap_or(now)
    }

    /// The mark moves only through a focused welcome, whether or not the captions rotate.
    pub fn welcoming(&self, now: u64) -> bool {
        self.visible && !self.reduced && !self.paused() && now < self.shown_at + WELCOME_MS
    }

    fn replay(&mut self, now: u64) {
        self.mark_at = (!self.reduced).then_some(now);
    }

    fn next_beat(&self) -> Option<u64> {
        let more = self.beats + 1 < PHRASES.len();
        (self.visible && !self.reduced && !self.held && more)
            .then(|| self.shown_at + ROTATE_MS * (self.beats as u64 + 1))
    }

    /// Advance the caption immediately at each beat.
    pub fn advance(&mut self, now: u64) {
        let now = self.clock(now);
        while let Some(at) = self.next_beat().filter(|&at| at <= now) {
            self.beats += 1;
            self.index = self.beats;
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
        let now = self.clock(now);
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

    /// No animation is active now; a hero still in its welcome schedules its next beat unless motion is reduced.
    pub fn at_rest(&self) -> bool {
        self.reduced || !self.animating()
    }

    /// When the next beat lands, for a timer; None while hidden, held, paused, on the last caption or motion is reduced.
    pub fn next_deadline(&self) -> Option<u64> {
        self.next_beat().filter(|_| !self.paused())
    }
}
