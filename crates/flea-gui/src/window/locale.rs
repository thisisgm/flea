//! One catalog worker per application, publishing immutable snapshots to every window.
use async_channel::{Receiver, Sender};
use flea::i18n::{I18n, Paths};
use std::io;
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

// How long a catalog read that raced a file replacement waits before reading again.
const SETTLE: Duration = Duration::from_millis(50);
// How soon the worker first stats its files while inotify cannot watch their folders; quiet stats slow down from here.
const POLL: Duration = Duration::from_millis(500);

enum Signal {
    Wake,
    Stop,
}

// The wake thread holds a sender too, so the service stops the worker with a message, not a disconnect.
struct Stop(mpsc::Sender<Signal>);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.send(Signal::Stop);
    }
}

#[derive(Clone)]
pub struct Snapshot {
    pub revision: u64,
    pub catalog: Arc<I18n>,
}

pub(crate) fn labels(locale: &Snapshot) -> super::composition::Labels {
    super::composition::Labels {
        name: locale.catalog.tr("window.column_name").into(),
        size: locale.catalog.tr("window.column_size").into(),
        modified: locale.catalog.tr("window.column_modified").into(),
    }
}

struct State {
    current: Option<Snapshot>,
    subscribers: Vec<Subscriber>,
}

struct Subscriber {
    sender: Sender<Snapshot>,
    pending: Receiver<Snapshot>,
}

// Clears the subscribers when the worker ends, so a receiver waiting on a dead worker's publish closes.
struct Closing(Arc<Mutex<State>>);

impl Drop for Closing {
    fn drop(&mut self) {
        // A poisoned lock still holds the subscribers, so a panic does not keep them open.
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .subscribers
            .clear();
    }
}

#[derive(Clone)]
pub struct Service {
    state: Arc<Mutex<State>>,
    _stop: Arc<Stop>,
}

impl Service {
    pub fn start(paths: Paths) -> io::Result<(Self, Receiver<Snapshot>)> {
        Self::start_with(paths, || {})
    }

    // `before_first` runs on the worker before its first load; a test passes one that panics.
    pub(crate) fn start_with(
        paths: Paths,
        before_first: impl FnOnce() + Send + 'static,
    ) -> io::Result<(Self, Receiver<Snapshot>)> {
        Self::start_loading(move || I18n::load(paths), before_first)
    }

    fn start_loading(
        load: impl FnOnce() -> I18n + Send + 'static,
        before_first: impl FnOnce() + Send + 'static,
    ) -> io::Result<(Self, Receiver<Snapshot>)> {
        let (send, initial) = async_channel::bounded(1);
        let state = Arc::new(Mutex::new(State {
            current: None,
            subscribers: vec![Subscriber {
                sender: send,
                pending: initial.clone(),
            }],
        }));
        let worker_state = state.clone();
        let (stop, stopping) = mpsc::channel();
        let waker = stop.clone();
        thread::Builder::new()
            .name("flea-catalogs".into())
            .spawn(move || {
                let _closing = Closing(worker_state.clone());
                before_first();
                let mut catalog = load();
                catalog.mark_paragraphs();
                let _ = catalog.locale().format_date(0);
                let mut revision = 1;
                loop {
                    // A language or catalog file replaced mid-read is read again, so no snapshot mixes two versions.
                    while !catalog.sources_unchanged() {
                        match stopping.recv_timeout(SETTLE) {
                            Err(mpsc::RecvTimeoutError::Timeout) => catalog.reload(),
                            Ok(Signal::Wake) => {}
                            _ => return,
                        }
                    }
                    let snapshot = Snapshot {
                        revision,
                        catalog: Arc::new(catalog),
                    };
                    {
                        let mut state = worker_state.lock().unwrap_or_else(PoisonError::into_inner);
                        state.current = Some(snapshot.clone());
                        state.subscribers.retain(|subscriber| {
                            if subscriber.sender.receiver_count() <= 1 {
                                return false;
                            }
                            if subscriber.sender.is_full() {
                                let _ = subscriber.pending.try_recv();
                            }
                            subscriber.sender.try_send(snapshot.clone()).is_ok()
                        });
                    }
                    // A reload can name other files, so the watch follows the catalog it just published.
                    let held = &snapshot.catalog;
                    let waker = waker.clone();
                    let mut dirs: Vec<_> =
                        held.watched_dirs().into_iter().map(Into::into).collect();
                    dirs.extend(
                        held.watched_paths()
                            .filter_map(crate::dirwake::DirWatch::file),
                    );
                    dirs.sort();
                    dirs.dedup();
                    let wake = crate::dirwake::start("catalogs", dirs, POLL, move || {
                        waker.send(Signal::Wake).is_ok()
                    })
                    .map_err(|error| {
                        eprintln!("flea-gui: catalogs wake: {error}; changes wait for the poll")
                    })
                    .ok();
                    // Check for pre-watch edits before waiting, then poll while a new catalog settles.
                    let mut backoff = crate::backoff::Backoff::new(POLL);
                    catalog = loop {
                        if let Some(prepared) = held.prepare_changed() {
                            break prepared;
                        }
                        let signal = if wake.is_some() && held.sources_unchanged() {
                            stopping.recv().ok()
                        } else {
                            match stopping.recv_timeout(backoff.wait()) {
                                Ok(signal) => Some(signal),
                                Err(mpsc::RecvTimeoutError::Timeout) => {
                                    backoff.grow();
                                    Some(Signal::Wake)
                                }
                                Err(mpsc::RecvTimeoutError::Disconnected) => None,
                            }
                        };
                        if !matches!(signal, Some(Signal::Wake)) {
                            return;
                        }
                    };
                    revision += 1;
                }
            })?;
        Ok((
            Self {
                state,
                _stop: Arc::new(Stop(stop)),
            },
            initial,
        ))
    }

    /// The service and its first snapshot, or Err when the worker could not start or died before publishing.
    pub fn launch(paths: Paths) -> io::Result<(Self, Snapshot)> {
        Self::first(Self::start_for_current_session(paths)?)
    }

    /// Start the catalog worker while the other launch services initialize.
    pub fn start_for_current_session(paths: Paths) -> io::Result<(Self, Receiver<Snapshot>)> {
        Self::start_loading(move || I18n::load_for_current_session(paths), || {})
    }

    #[cfg(test)]
    pub(crate) fn launch_with(
        paths: Paths,
        before_first: impl FnOnce() + Send + 'static,
    ) -> io::Result<(Self, Snapshot)> {
        Self::first(Self::start_with(paths, before_first)?)
    }

    /// A fixed snapshot with no background catalog thread, for deterministic TestAppContext tests.
    #[cfg(test)]
    pub(crate) fn static_for_test(catalog: Arc<I18n>) -> (Self, Snapshot) {
        let snapshot = Snapshot {
            revision: 1,
            catalog,
        };
        let state = Arc::new(Mutex::new(State {
            current: Some(snapshot.clone()),
            subscribers: Vec::new(),
        }));
        let (stop, _stopping) = mpsc::channel();
        (
            Self {
                state,
                _stop: Arc::new(Stop(stop)),
            },
            snapshot,
        )
    }

    pub fn first((service, initial): (Self, Receiver<Snapshot>)) -> io::Result<(Self, Snapshot)> {
        // A worker that ended before publishing closed the channel; main refuses the launch with exit 2.
        let first = initial
            .recv_blocking()
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok((service, first))
    }

    pub fn subscribe(&self) -> Receiver<Snapshot> {
        let (sender, receiver) = async_channel::bounded(1);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(snapshot) = &state.current {
            let _ = sender.try_send(snapshot.clone());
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

    pub fn current(&self) -> Option<Snapshot> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .current
            .clone()
    }
}
