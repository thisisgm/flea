//! The listing's cap and minimum drawn time, with a complete pair retained until one commit.
use super::{states::State, Held};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    time::Duration,
};

mod landing;
mod progress;
mod session;
pub use progress::{Clock, Progress};
pub use session::{Generation, Session};

#[cfg(test)]
#[path = "swap_proptest.rs"]
mod swap_proptest;

pub const CAP_MS: u64 = crate::feedback::delay::SHOW_AFTER_MS;
pub const HOLD_MS: u64 = 150;
pub const MIN_SHOW_MS: u64 = 100;
pub const PARKED_WAIT_MS: u64 = crate::window::startup::LISTING_WAIT_MS;

pub fn show_left(since: Option<u64>, now: u64) -> u64 {
    since.map_or(0, |since| {
        since.saturating_add(MIN_SHOW_MS).saturating_sub(now)
    })
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// A settled folder is updated in place and never gives way to a loading frame.
    pub in_place: bool,
    /// Grid owns its viewport and already holds its presented tiles until their replacement is ready.
    pub independent_viewport: bool,
    pub supersede: bool,
    pub clear_at_once: bool,
    pub kept_query: String,
    pub search: bool,
    /// The backend echoes the primary listing request number on its initial pair.
    pub(crate) numbered: bool,
    pub(crate) contents_refresh: bool,
    pub hold_walk: bool,
    pub restore_name: Option<String>,
    /// Fresh took over a list that might already have requested a deep first window.
    pub(crate) start_at_top: bool,
    // The Esc relist a search exit arms; only its failure drops the cursor file armed for the next listing.
    pub relist: bool,
    /// Another program's change asked for this listing, and nothing of this window's has joined it.
    pub(crate) watched: bool,
}

pub struct Pending {
    pub path: String,
    pub total: Option<usize>,
    pub(crate) folder: flea::protocol::FolderFacts,
    pub first: usize,
    pub ready: Option<Held>,
    pub following: Option<Held>,
    pub parked_until: Option<u64>,
    pub retained_start: Option<usize>,
    pub retained_cursor: Option<usize>,
    pub options: Options,
}

#[derive(Default, Debug)]
pub struct Counters {
    pub holds: usize,
    pub fallbacks: usize,
    pub waits: usize,
    pub blank_frames: usize,
    pub loading_frames: usize,
    pub commits: usize,
    pub shown_ms: u64,
    pub last_ms: u64,
    pub last_end: &'static str,
}

#[derive(Default)]
pub struct Frames {
    pub blank: Cell<usize>,
    pub loading: Cell<usize>,
}

impl Frames {
    pub fn record(&self, blank: bool, loading: bool) {
        if blank {
            self.blank.set(self.blank.get() + 1);
        }
        if loading {
            self.loading.set(self.loading.get() + 1);
        }
    }
}

/// A standing filter's numbered barrier: a same-folder listing commits only once the filter settled its numbering.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FilterBarrier {
    pub standing: bool,
    pub settled: Option<usize>,
    // When a filter that never answers stops holding the ready listing back.
    pub until: u64,
}

// What answers an armed pair, set each time a listed line arms it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Own {
    // A sort's own window at this count, which a window error can answer.
    Sort(usize),
    // The listing's own first rows at this count, which only a rows line answers.
    Listing(usize),
    // Its own window failed or was refused, so only the window asked at an answer's start lands it.
    #[default]
    Asked,
}

#[derive(Clone, Copy)]
pub(crate) enum Displaced {
    Pair,
    Rows,
}

#[derive(Default)]
pub struct Swap {
    /// The previous wire numbering retained by the last in-place commit.
    pub(crate) retained_listing: Option<usize>,
    /// The Fresh takeover whose commit also sends Grid to the scroll origin.
    pub(crate) fresh_top_listing: Option<usize>,
    pub pending: Option<Pending>,
    pub(crate) unheld_total: Option<usize>,
    pub(crate) unheld_own: Own,
    // A complete unheld pair the filter barrier holds back until it settles that numbering.
    pub(crate) unheld_ready: Option<(Held, Own)>,
    // The first-window count the committed listing asked for.
    pub(crate) listing_first: usize,
    // The search generation and first-window count its query sent, including walking reanswers.
    pub(crate) search_first: Option<(Generation, usize)>,
    // The first-window count each sort still out asked for, oldest first.
    pub(crate) sorts_out: VecDeque<usize>,
    // What can still reply from the old unheld sort.
    pub(crate) displaced: Option<Displaced>,
    pub session: Session,
    pub holding: bool,
    pub fell_back: bool,
    /// The fallen-back mark and caption may draw: the listing has been out `delay::SHOW_AFTER_MS`.
    pub revealed: bool,
    pub since: u64,
    pub mark_since: Option<u64>,
    pub(crate) observed: Rc<RefCell<super::presentation::Observed>>,
    pub counters: Counters,
    /// Counts each time the rows changed for any other reason than a watched listing landing.
    pub(crate) own_landings: usize,
    pub frames: Rc<Frames>,
    pub mark: Rc<crate::feedback::spinner::Crawl>,
    pub(crate) filter: FilterBarrier,
    pub input_at: u64,
    pub rows_at: u64,
}

impl Swap {
    pub(crate) fn publish_search(&mut self, session: Session, first: usize) {
        let generation = session.generation();
        debug_assert!(generation >= self.session.generation());
        if generation != self.session.generation() {
            self.search_first = Some((generation, first));
        }
        self.session = session;
    }

    /// inputToRows' second half: stamped once, and only after an input, as v0.3.12's PaneSwap.qml does; the launch listing is no input.
    pub(crate) fn stamp_rows(&mut self, now: u64) {
        if self.rows_at == 0 && self.input_at > 0 {
            self.rows_at = now;
        }
    }

    pub fn begin(
        &mut self,
        path: String,
        first: usize,
        state: &State,
        options: Options,
        now: u64,
    ) -> bool {
        if self.busy() && !options.supersede {
            return false;
        }
        self.mark_shown(false, now);
        let available = self.observed.borrow().available;
        self.observed = Rc::new(RefCell::new(super::presentation::Observed {
            available,
            ..Default::default()
        }));
        self.holding = !options.clear_at_once
            && state.kind != super::states::Kind::Loading
            && (!state.search || options.hold_walk);
        if self.holding {
            self.counters.holds += 1;
        }
        self.fell_back = false;
        // Only a superseded busy wait is still revealed here; its mark already drew, so the next wait shows it at its cap.
        self.revealed &= self.busy();
        self.since = now;
        self.input_at = now;
        self.rows_at = 0;
        self.discard_unheld();
        self.pending = Some(Pending {
            path,
            total: None,
            folder: Default::default(),
            first,
            ready: None,
            following: None,
            parked_until: None,
            retained_start: None,
            retained_cursor: None,
            options,
        });
        true
    }

    /// A read this window asked for that the listing out answers too, so that listing is no longer only the watch's.
    pub(crate) fn own(&mut self) {
        if let Some(pending) = self.pending.as_mut() {
            pending.options.watched = false;
        }
    }

    pub(crate) fn watched(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.options.watched)
    }

    pub(crate) fn has_ready(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.ready.is_some())
    }

    pub fn busy(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| !pending.options.search)
    }

    pub(crate) fn retains_rows(&self) -> bool {
        self.holding
            && self
                .pending
                .as_ref()
                .is_some_and(|pending| pending.options.in_place)
    }

    pub fn expire(&mut self, now: u64) -> bool {
        if !self.busy()
            || self.retains_rows()
            || self.fell_back
            || (!self.revealed && !crate::feedback::delay::due(self.since, now))
        {
            return false;
        }
        if self.holding {
            self.counters.fallbacks += 1;
        }
        self.holding = false;
        self.fell_back = true;
        self.counters.last_ms = now.saturating_sub(self.since);
        self.counters.last_end = "expired";
        true
    }

    /// A fallen-back listing still out `delay::SHOW_AFTER_MS` after its request may draw its mark; true only when that changes.
    pub fn reveal(&mut self, now: u64) -> bool {
        if self.revealed
            || !self.fell_back
            || !self.busy()
            || !crate::feedback::delay::due(self.since, now)
        {
            return false;
        }
        self.revealed = true;
        true
    }

    pub fn show_left(&self, now: u64) -> u64 {
        show_left(self.mark_since, now)
    }

    pub fn awaiting_visibility(&self) -> bool {
        let observed = self.observed.borrow();
        self.mark_since.is_none() && !observed.wait_unavailable && observed.outstanding_loading > 0
    }

    pub fn can_land(&self, now: u64) -> bool {
        !self.awaiting_visibility() && self.show_left(now) == 0
    }

    pub fn mark_shown(&mut self, shown: bool, now: u64) {
        match (shown, self.mark_since) {
            (true, None) => self.mark_since = Some(now),
            (false, Some(since)) => {
                self.counters.shown_ms = now.saturating_sub(since);
                self.mark_since = None;
            }
            _ => {}
        }
    }

    // The crawl starts with the first frame that draws the mark; reduced motion keeps it at rest.
    pub fn crawling(&self, reduced_motion: bool) -> bool {
        !reduced_motion && self.mark.shown()
    }

    pub fn deadline(&self, now: u64) -> Option<Duration> {
        if !self.busy() {
            return None;
        }
        let pending = self.pending.as_ref()?;
        if pending.retained_start.is_some() {
            return None;
        }
        if self.retains_rows() && pending.ready.is_none() {
            return None;
        }
        if pending.ready.is_some() && self.awaiting_visibility() {
            return None; // The window's existing transition timer owns the feedback deadline.
        }
        if pending.ready.is_some() && pending.parked_until.is_none() {
            return Some(Duration::from_millis(self.show_left(now)));
        }
        let reveal = if self.fell_back {
            None
        } else if self.revealed {
            Some(now)
        } else {
            Some(crate::feedback::delay::due_at(self.since))
        };
        let at = pending.parked_until.into_iter().chain(reveal).min()?;
        Some(Duration::from_millis(at.saturating_sub(now)))
    }

    pub fn end(&mut self, now: u64, reason: &'static str) {
        if self.mark_since.is_none() && self.observed.borrow().loading_submissions > 0 {
            self.observed.borrow_mut().unobserved_releases += 1;
        }
        self.pending = None;
        self.discard_unheld();
        // The trace measures the hold, which already ended when its cap expired.
        if !self.fell_back {
            self.counters.last_ms = now.saturating_sub(self.since);
            self.counters.last_end = reason;
        }
        self.holding = false;
        self.fell_back = false;
        self.revealed = false;
        self.mark_shown(false, now);
    }

    fn discard_unheld(&mut self) {
        if !self.sorts_out.is_empty() {
            self.displaced = Some(Displaced::Pair);
        } else if self.unheld_total.is_some() {
            self.displaced.get_or_insert(Displaced::Rows);
        }
        self.unheld_total = None;
        self.unheld_ready = None;
        self.sorts_out.clear();
    }
}
