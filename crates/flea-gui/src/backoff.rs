//! Spaces out a fallback poll that keeps finding nothing, so a watch that cannot arm costs no steady wakeups.
use std::time::Duration;

const STEPS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(30),
];

/// Waits the caller's own interval first, then 2 s, 5 s and 30 s until a change resets it.
pub(crate) struct Backoff {
    first: Duration,
    wait: Duration,
}

impl Backoff {
    pub(crate) fn new(first: Duration) -> Self {
        Self { first, wait: first }
    }

    pub(crate) fn wait(&self) -> Duration {
        self.wait
    }

    /// The last wait found nothing. An interval already past every step keeps its own length.
    pub(crate) fn grow(&mut self) {
        if let Some(&next) = STEPS.iter().find(|&&step| step > self.wait) {
            self.wait = next;
        }
    }

    pub(crate) fn reset(&mut self) {
        self.wait = self.first;
    }
}

#[cfg(test)]
mod tests {
    use super::Backoff;
    use std::time::Duration;

    #[test]
    fn a_quiet_poll_slows_to_the_cap_and_a_change_starts_it_over() {
        let mut backoff = Backoff::new(Duration::from_millis(500));
        let mut waits = Vec::new();
        for _ in 0..6 {
            waits.push(backoff.wait().as_millis());
            backoff.grow();
        }
        assert_eq!(waits, [500, 2_000, 5_000, 30_000, 30_000, 30_000]);
        backoff.reset();
        assert_eq!(backoff.wait(), Duration::from_millis(500));
        let mut hourly = Backoff::new(Duration::from_secs(3600));
        hourly.grow();
        assert_eq!(hourly.wait(), Duration::from_secs(3600));
    }
}
