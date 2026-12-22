use super::{
    diagnostics::Diagnostics,
    portal,
    source::{Sources, Stamp, INPUT_COUNT},
    wake::Signal,
    Snapshot,
};
use async_channel::{Receiver, Sender};
use std::{
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::Duration,
};

struct Subscriber {
    sender: Sender<Snapshot>,
    pending: Receiver<Snapshot>,
}

struct State {
    current: Snapshot,
    #[cfg(test)]
    published: u64,
    subscribers: Vec<Subscriber>,
    // False once no worker will publish again, so a later subscribe gets the current snapshot and a closed channel.
    open: bool,
}

impl State {
    fn publish(&mut self, snapshot: Snapshot) {
        if self.current == snapshot {
            return;
        }
        self.current = snapshot.clone();
        #[cfg(test)]
        {
            self.published += 1;
        }
        self.subscribers.retain(|subscriber| {
            if subscriber.sender.receiver_count() <= 1 {
                return false;
            }
            if subscriber.sender.is_full() {
                let _ = subscriber.pending.try_recv();
            }
            subscriber.sender.try_send(snapshot.clone()).is_ok()
        });
    }

    fn close(&mut self) {
        self.open = false;
        self.subscribers.clear();
    }
}

// Clears the subscribers when the worker ends, so every reader's channel closes instead of waiting on a dead worker.
struct Closing(Arc<Mutex<State>>);

impl Drop for Closing {
    fn drop(&mut self) {
        // A poisoned lock still holds the subscribers, so a panic does not keep them open.
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .close();
    }
}

// Dropped with the last Service clone, so the worker stops at once though the waker still holds a sender.
struct Stop(Sender<Signal>);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.try_send(Signal::Stop);
    }
}

#[derive(Clone)]
pub struct Service {
    state: Arc<Mutex<State>>,
    _stop: Arc<Stop>,
}

/// Omarchy's launch fallback. Standalone desktops use the bundled family.
pub(super) const FALLBACK_FAMILY: &str = "JetBrainsMono Nerd Font";
/// How soon the worker first checks inputs during watch fallback, slowing while they hold still, or retries a font probe.
pub(super) const TICK: Duration = Duration::from_millis(500);

// How long inputs must hold still before they are read; Omarchy's swap and an editor's save each land well inside it.
const SETTLE: Duration = Duration::from_millis(20);

/// The longest a timed-out probe's patient retry may take to publish: one tick, the settle and the retry's own deadline.
#[cfg(test)]
pub(crate) const RETRY_PUBLISH: Duration = TICK
    .saturating_add(SETTLE)
    .saturating_add(super::face::PATIENT);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ReportState {
    #[default]
    Clean,
    // The slot identifies the path, even if stat could not give it a stamp.
    Reported(Stamp),
}

impl ReportState {
    fn fail(&mut self, stamp: Stamp, emit: impl FnOnce()) {
        let previous = std::mem::replace(self, Self::Reported(stamp));
        if previous != *self {
            emit();
        }
    }
}

fn timed_out(probe: &Option<std::io::Error>) -> bool {
    probe
        .as_ref()
        .is_some_and(|error| error.kind() == std::io::ErrorKind::TimedOut)
}

fn launch_portal(
    sources: &Sources,
    sender: &Sender<Signal>,
) -> (
    Option<portal::Worker>,
    Option<flea::desktop_theme::PortalAppearance>,
    Option<portal::Initial>,
) {
    let Some(path) = sources.portal_path() else {
        return (None, None, None);
    };
    let cached = portal::cached(path);
    match portal::start(
        path.into(),
        cached,
        sender.clone(),
        sources.diagnostics.clone(),
    ) {
        Ok((worker, reply)) => (Some(worker), cached, Some(reply)),
        Err(error) => {
            sources.diagnostics.presentation("portal worker", error);
            (None, cached, None)
        }
    }
}

impl Service {
    /// Never refuses a launch: an unreadable input counts as absent and a failed font probe keeps the fallback family, each logged, so the first frame is already complete.
    pub fn start() -> (Self, Snapshot) {
        Self::start_with(Sources::current(), TICK, || {})
    }

    // `before_watch` lets tests control what happens between the launch read and arming.
    pub(super) fn start_with(
        sources: Sources,
        tick: Duration,
        before_watch: impl FnOnce() + Send + 'static,
    ) -> (Self, Snapshot) {
        Self::prepare_with(sources, tick).start_with(before_watch)
    }

    /// Resolve the first snapshot off-thread while the rest of launch can still fail.
    pub fn prepare() -> Prepared {
        let mut sources = Sources::current();
        sources.diagnostics = Diagnostics::pending();
        Self::prepare_with(sources, TICK)
    }

    fn prepare_with(sources: Sources, tick: Duration) -> Prepared {
        let seen = sources.stamps();
        let (inputs, failures) = sources.read_for_launch();
        let mut reported = [ReportState::Clean; INPUT_COUNT];
        for (at, failure) in failures {
            reported[at].fail(seen.files[at], || {
                sources.diagnostics.presentation("input", failure)
            });
        }
        let (stop, stopping) = async_channel::unbounded();
        let omarchy = sources.omarchy_dir();
        let (portal_worker, mut appearance, reply) = launch_portal(&sources, &stop);
        if !omarchy && !sources.desktop(&inputs).has_disk_palette() {
            appearance = reply.and_then(portal::Initial::wait).or(appearance);
        }
        let fallback = if omarchy {
            FALLBACK_FAMILY
        } else {
            super::bundled_font::BUNDLED_FAMILY
        };
        let (initial, probe) = sources.resolve_with(
            &inputs,
            fallback,
            appearance,
            super::face::fc_match,
            super::face::LAUNCH,
        );
        let retry = timed_out(&probe);
        if let Some(error) = probe {
            sources.diagnostics.presentation("font probe", error);
        }
        let state = Arc::new(Mutex::new(State {
            current: initial.clone(),
            #[cfg(test)]
            published: 0,
            subscribers: Vec::new(),
            open: true,
        }));
        let worker = worker::Worker {
            state,
            sources,
            seen,
            inputs,
            reported,
            retry,
            appearance,
            portal: portal_worker,
            omarchy,
            watching: None,
            tick,
            stopping,
            sender: stop.clone(),
        };
        Prepared {
            worker,
            initial,
            stop,
        }
    }
}

/// The resolved snapshot and inputs to watch once the window launch is accepted.
pub struct Prepared {
    worker: worker::Worker,
    initial: Snapshot,
    stop: Sender<Signal>,
}

impl Prepared {
    pub fn start(self) -> (Service, Snapshot) {
        self.start_with(|| {})
    }

    fn start_with(self, before_watch: impl FnOnce() + Send + 'static) -> (Service, Snapshot) {
        let Self {
            worker,
            initial,
            stop,
        } = self;
        let state = worker.state.clone();
        let diagnostics = worker.sources.diagnostics.clone();
        diagnostics.publish();
        let spawned = thread::Builder::new()
            .name("flea-presentation".into())
            .spawn(move || {
                let _closing = Closing(worker.state.clone());
                before_watch();
                let mut worker = worker;
                worker.watching = worker::watch_files(
                    &worker.sources,
                    &worker.seen.fontconfig.links,
                    worker.tick,
                    &worker.sender,
                );
                let diagnostics = worker.sources.diagnostics.clone();
                worker.run(|error| diagnostics.presentation("input", error));
            });
        if let Err(error) = spawned {
            diagnostics.presentation("watcher", error);
            state.lock().unwrap_or_else(PoisonError::into_inner).close();
        }
        (
            Service {
                state,
                _stop: Arc::new(Stop(stop)),
            },
            initial,
        )
    }
}

impl Service {
    #[cfg(test)]
    pub(crate) fn publications(&self) -> u64 {
        self.state
            .lock()
            .expect("presentation subscribers")
            .published
    }

    pub(crate) fn subscribe(&self) -> Receiver<Snapshot> {
        let (sender, receiver) = async_channel::bounded(1);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = sender.try_send(state.current.clone());
        if !state.open {
            return receiver;
        }
        state
            .subscribers
            .retain(|subscriber| subscriber.sender.receiver_count() > 1);
        state.subscribers.push(Subscriber {
            sender,
            pending: receiver.clone(),
        });
        receiver
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "service_report_tests.rs"]
mod report_tests;

#[path = "service_worker.rs"]
mod worker;
