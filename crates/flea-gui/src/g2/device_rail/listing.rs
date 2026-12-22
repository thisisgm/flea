//! The gio mount listing used by the phone and network rows.
use super::process::{Job, Outcome, MISSING};

pub const POLL_MS: u64 = 5_000;
pub const TIMEOUT_MS: u64 = 10_000;
const ACTIVATION_INTERVAL_MS: u64 = 2_000;
pub(super) const MAX_RETRIES: u32 = 3;

/// What the listing asks of its driver.
#[derive(Debug)]
pub enum Effect {
    Start(Job),
    Kill,
    Listed,
}

#[derive(Clone, Debug, Default)]
pub struct Listing {
    /// The last listing that finished on time.
    pub text: String,
    /// True once the first listing answered, timed out or not.
    pub answered: bool,
    /// Off parks the poll; the last listing stands.
    pub active: bool,
    /// Kernel and runtime wakes stand in for the idle poll once a listing has answered.
    pub event_driven: bool,
    pub running: bool,
    poll_again: bool,
    timed_out: bool,
    has_listing: bool,
    // gio is not installed: only a window's return or a device follow-up asks again.
    missing: bool,
    last_poll: Option<u64>,
    deadline: Option<u64>,
    followup_at: Option<u64>,
    activation_at: Option<u64>,
    retry_at: Option<u64>,
    retries: u32,
    // gio kept failing past its retries: parked like a missing one until something asks again.
    parked: bool,
}

impl Listing {
    pub fn new() -> Self {
        Self {
            active: true,
            ..Self::default()
        }
    }

    pub(super) fn follow_device_wake(&mut self, now: u64) {
        self.followup_at.get_or_insert(now + POLL_MS);
    }

    pub(super) fn refresh_on_activation(&mut self, now: u64) -> Vec<Effect> {
        let earliest = self.last_poll.map_or(now, |at| at + ACTIVATION_INTERVAL_MS);
        self.activation_at.get_or_insert(earliest.max(now));
        self.tick(now)
    }

    /// A poll asked for mid-listing runs the moment the listing ends instead of being dropped.
    pub fn poll(&mut self, now: u64) -> Vec<Effect> {
        if !self.active {
            return Vec::new();
        }
        if self.running {
            self.poll_again = true;
            return Vec::new();
        }
        let retrying = self.retry_at.is_some();
        self.retry_at = None;
        if !retrying {
            self.retries = 0;
            self.parked = false;
        }
        if self.followup_at.is_some_and(|at| now >= at) {
            self.followup_at = None;
        }
        self.activation_at = None;
        self.last_poll = Some(now);
        self.timed_out = false;
        self.running = true;
        self.deadline = Some(now + TIMEOUT_MS);
        vec![Effect::Start(Job::c_locale(vec![
            "gio".into(),
            "mount".into(),
            "-li".into(),
        ]))]
    }

    pub fn tick(&mut self, now: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        if !self.active {
            self.last_poll = None;
            self.followup_at = None;
            self.activation_at = None;
            self.retry_at = None;
            self.retries = 0;
            self.parked = false;
        }
        if self.poll_due(now).is_some_and(|at| now >= at) {
            out.extend(self.poll(now));
        }
        if self.deadline.is_some_and(|at| now >= at) {
            self.deadline = None;
            if self.running {
                self.timed_out = true;
                out.push(Effect::Kill);
            }
        }
        out
    }

    fn poll_due(&self, now: u64) -> Option<u64> {
        if !self.active || self.running {
            return None;
        }
        // An armed watch turns every real change into a wake, so a held listing needs no timer; a failure has its own.
        let failing = self.parked || self.retry_at.is_some();
        let periodic = !self.missing && !failing && !(self.event_driven && self.has_listing);
        let periodic = periodic.then(|| self.last_poll.map_or(now, |start| start + POLL_MS));
        self.followup_at
            .into_iter()
            .chain(self.activation_at)
            .chain(self.retry_at)
            .chain(periodic)
            .min()
    }

    pub fn due(&self, now: u64) -> Option<u64> {
        self.poll_due(now).into_iter().chain(self.deadline).min()
    }

    pub fn timed_out(&self) -> bool {
        self.timed_out
    }

    pub fn exited(&mut self, outcome: &Outcome, now: u64) -> Vec<Effect> {
        self.running = false;
        self.deadline = None;
        let mut out = Vec::new();
        self.missing = outcome.code == MISSING;
        if !self.timed_out && outcome.code == 0 {
            self.has_listing = true;
            self.text = outcome.stdout.clone();
            self.retries = 0;
            self.retry_at = None;
            out.push(Effect::Listed);
        } else if self.missing {
            self.retry_at = None;
        } else if self.retries < MAX_RETRIES {
            // A transient failure retries a bounded number of times, then idles until a wake or a window's return.
            self.retries += 1;
            self.retry_at = self.active.then_some(now + POLL_MS);
        } else {
            self.parked = true;
        }
        self.answered = true;
        if std::mem::take(&mut self.poll_again) {
            out.extend(self.poll(now));
        }
        out
    }
}
