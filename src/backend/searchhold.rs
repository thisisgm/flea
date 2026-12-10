// The adaptive query hold is documented under "searchquery" in docs/protocol.md.
use crate::backend::events::Event;
use crate::backend::searchreq::{emit_session_answer, Answer};
use crate::backend::searchsession::{Session, WalkScores};
use crate::backend::state::{State, Tables};
use crate::backend::thumbs::Pool;
use std::io::Write;
use crate::backend::events::Sender;
use std::time::{Duration, Instant};

// The listing swap's cap, ui/js/Swap.js HOLD_MS, so a key waits no longer for a walk than a folder waits for a listing.
pub(crate) const HOLD: Duration = Duration::from_millis(150);
// Keep walks of up to 100,000 rows eligible for one settled answer.
pub(crate) const EARLY_RELEASE_INDEXED: usize = 100_001;
const EMPTY_RETRY_ROWS: usize = 50_000;

#[cfg(test)]
thread_local! {
    pub(crate) static POISON_BEFORE_HOLD_REARM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// The newest query asked while the walk runs, not yet answered; the session's `hold_until` is its cap.
pub(crate) struct Held {
    pub gen: usize,
    pub query: String,
    pub count: usize,
    retry_at: usize,
    scores: Option<WalkScores>,
    scored: usize,
}

impl Session {
    // Answers at once unless a walk runs that will announce its landing and its one hold window is still open; then the query waits.
    pub(crate) fn ask(&mut self, gen: usize, query: &str, count: usize, loop_tx: &Sender<Event>) -> Option<Answer> {
        if gen <= self.last_answered_gen || self.held.as_ref().is_some_and(|held| gen <= held.gen) {
            return None;
        }
        #[cfg(test)]
        if query == super::searchjobs::INJECTED_PANIC_QUERY {
            let mut index = self.index.lock().unwrap();
            index.push("alpha-panic.txt", false);
            panic!("injected panic after index mutation");
        }
        let now = Instant::now();
        // An empty query answers the folder's listing. At the cap the partial index answers at once.
        if query.is_empty()
            || !self.walking()
            || self.announced
            || self.hold_until.is_some_and(|until| until <= now)
        {
            self.held = None;
            return self.query(gen, query, count);
        }
        if self.hold_until.is_none() {
            let until = now + HOLD;
            self.hold_until = Some(until);
            let timer = loop_tx.clone();
            std::thread::spawn(move || {
                // Sleeps to the stamped cap, not from the thread's own start, so the event never arrives before the cap it checks.
                std::thread::sleep(until.saturating_duration_since(Instant::now()));
                let _ = timer.send(Event::SearchHeld);
            });
        }
        self.held = Some(Held {
            gen,
            query: query.to_string(),
            count,
            retry_at: EARLY_RELEASE_INDEXED,
            scores: None,
            scored: 0,
        });
        if self.early_hold_due() {
            return self.answer_held();
        }
        None
    }

    pub(crate) fn early_hold_due(&self) -> bool {
        self.walking()
            && self
                .held
                .as_ref()
                .is_some_and(|held| self.probes.hold_wake_due(held.retry_at))
    }

    // Answer from the whole index on landing, or from the partial index on early release or at the cap.
    pub(crate) fn answer_held(&mut self) -> Option<Answer> {
        let mut held = self.held.take()?;
        let early = self.walking()
            && !self.announced
            && self.hold_until.is_some_and(|until| Instant::now() < until);
        if !early && held.scores.is_none() {
            return self.query(held.gen, &held.query, held.count);
        }
        if early && !self.probes.hold_wake_due(held.retry_at) {
            self.held = Some(held);
            return None;
        }

        // An empty preview keeps the published answer and its scroll and scoring state live.
        let rest = self.pending_rest.take();
        std::mem::swap(&mut self.walk_scores, &mut held.scores);
        std::mem::swap(&mut self.scored_len, &mut held.scored);
        let matched = self.matched_index_len;
        let published = std::mem::replace(&mut self.last_query, held.query.clone());
        let published_matches = std::mem::take(&mut self.last_matches);
        self.tags.arm();
        let answer = self.answer_walked(&held.query, held.count);
        if !early || !answer.walking || answer.total != 0 {
            return Some(self.record_answer(held.gen, &held.query, held.count, answer));
        }

        self.pending_rest = rest;
        std::mem::swap(&mut self.walk_scores, &mut held.scores);
        std::mem::swap(&mut self.scored_len, &mut held.scored);
        self.matched_index_len = matched;
        self.last_query = published;
        self.last_matches = published_matches;
        held.retry_at = answer.indexed.saturating_add(EMPTY_RETRY_ROWS);
        // Inject after scoring has released its own index locks.
        #[cfg(test)]
        if POISON_BEFORE_HOLD_REARM.replace(false) {
            let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _guard = self.index.lock().expect("the index starts unpoisoned");
                panic!("injected panic before hold rearm");
            }));
            assert!(panicked.is_err() && self.index.is_poisoned());
        }
        let _index = self
            .index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.probes.rearm_hold_wake(held.retry_at);
        self.held = Some(held);
        None
    }

    // A stop answers the newest query asked, so a held one becomes the standing query unanswered.
    pub(crate) fn stand_held(&mut self) {
        if let Some(held) = self.held.take() {
            self.last_answered_gen = held.gen;
            self.standing = Some((held.gen, held.query, held.count));
        }
    }
}

// The cap passed with the query still held: the partial index answers it, and the walk's landing re-runs it.
pub fn on_search_held(out: &mut impl Write, st: &mut State, tb: &Tables, pool: &Pool) {
    let answer = match st.search_session.as_mut() {
        Some(session) if session.hold_until.is_some_and(|until| until <= Instant::now()) => session.answer_held(),
        _ => None,
    };
    if let Some(answer) = answer {
        emit_session_answer(out, st, tb, pool, &answer);
    }
}
