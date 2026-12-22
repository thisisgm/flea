//! The launch's lsblk answer and hostname, read during window setup so DEVICES can draw in frame one.
use crate::g2::device_rail::process::{Event, Handle, Job, Runner, ThreadRunner};
use async_io::Timer;
use flea::ui_logic_device_rail::devices::LSBLK_ARGV;
use futures_lite::future;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// lsblk answers in about 5 ms; one that is slower is killed and the rail's own poll lists instead.
const WAIT: Duration = Duration::from_millis(60);

pub struct Seed {
    pub listing: String,
    pub hostname: String,
}

static SEED: Mutex<Option<Seed>> = Mutex::new(None);

/// Dropping the startup probe on any error also kills and reaps its process through the existing runner.
pub struct Probe(Handle);

impl Drop for Probe {
    fn drop(&mut self) {
        self.0.kill();
        // Startup errors can exit the app immediately, so the runner must reap before this owner returns.
        while self.0.events.recv_blocking().is_ok() {}
    }
}

impl Probe {
    fn listing(self, deadline: Instant) -> Option<String> {
        let (_keep, never) = async_channel::bounded::<()>(1);
        self.listing_until(deadline, never)
    }

    fn listing_until(
        self,
        deadline: Instant,
        cancel: async_channel::Receiver<()>,
    ) -> Option<String> {
        let outcome = async {
            loop {
                if let Event::Exited(outcome) = self.0.events.recv().await.ok()? {
                    break (outcome.code == 0).then_some(outcome.stdout);
                }
            }
        };
        let stop = async {
            future::or(
                async {
                    Timer::at(deadline).await;
                },
                async {
                    let _ = cancel.recv().await;
                },
            )
            .await;
            None
        };
        future::block_on(future::or(outcome, stop))
    }
}

/// Off-thread startup probe whose wait, hostname read, and timeout reap never run on GUI callbacks.
pub struct ReadyProbe {
    ready: async_channel::Receiver<Seed>,
    _cancel: async_channel::Sender<()>,
    #[cfg(test)]
    done: async_channel::Receiver<()>,
}

impl ReadyProbe {
    pub(crate) fn from_handle(handle: Handle, wait: Duration) -> Self {
        let (seed_tx, ready) = async_channel::bounded(1);
        let (_cancel, cancel_rx) = async_channel::bounded::<()>(1);
        #[cfg(test)]
        let (done_tx, done) = async_channel::bounded::<()>(1);
        let started = Instant::now();
        let _ = std::thread::Builder::new()
            .name("flea-rail-seed".into())
            .spawn(move || {
                #[cfg(test)]
                let _done = done_tx;
                let probe = Probe(handle);
                if let Some(listing) = probe.listing_until(started + wait, cancel_rx) {
                    let hostname = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
                    let _ = seed_tx.try_send(Seed { listing, hostname });
                }
            });
        Self {
            ready,
            _cancel,
            #[cfg(test)]
            done,
        }
    }

    /// Takes a completed seed without blocking; any unfinished probe is cancelled and reaped off-thread.
    pub fn mount_ready(self) {
        if let Ok(seed) = self.ready.try_recv() {
            *SEED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(seed);
        }
    }

    #[cfg(test)]
    pub(crate) fn drained(&self) -> async_channel::Receiver<()> {
        self.done.clone()
    }
}

/// Starts lsblk off-thread before opening the window so its wait and cleanup never block GUI callbacks.
pub fn start_ready() -> ReadyProbe {
    ReadyProbe::from_handle(ThreadRunner.start(Job::plain(LSBLK_ARGV)), WAIT)
}

/// Starts lsblk before opening the window so its work overlaps renderer setup.
pub fn start() -> Probe {
    Probe(ThreadRunner.start(Job::plain(LSBLK_ARGV)))
}

/// Waits a bounded time for the started lsblk and keeps a clean answer for the window's rail.
pub fn finish(probe: Probe, started: Instant) {
    if let Some(listing) = probe.listing(started + WAIT) {
        let hostname = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
        *SEED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
            Some(Seed { listing, hostname });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TEST_WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn rail_seed_early_startup_error_and_deadline_kill_and_reap_real_children() {
        fn startup(probe: Probe, settings: Result<(), ()>) -> Result<(), ()> {
            let _probe = probe;
            settings?;
            Ok(())
        }
        for timed_out in [false, true] {
            let probe = Probe(ThreadRunner.start(Job::plain(&["sleep", "60"])));
            let events = probe.0.events.clone();
            let deadline = Instant::now() + TEST_WAIT;
            while !matches!(events.try_recv(), Ok(Event::Started)) {
                assert!(Instant::now() < deadline, "real child starts");
                std::thread::sleep(Duration::from_millis(1));
            }
            if timed_out {
                assert!(probe.listing(Instant::now()).is_none());
            } else {
                assert!(startup(probe, Err(())).is_err());
            }
            assert!(
                events.is_closed(),
                "runner ended after reaping the real child"
            );
            assert!(
                Instant::now() < deadline,
                "sleep was killed before its normal exit"
            );
        }
    }
}

#[cfg(test)]
#[path = "source_seed_launch_tests.rs"]
mod launch_tests;

/// The first rail mount takes the seed; a later window lists through its own poll.
pub fn take() -> Option<Seed> {
    SEED.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
}
