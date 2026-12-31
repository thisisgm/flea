//! Settings writes use the core CLI's locked merge; re-reads and child processes stay off the UI thread.
use crate::g2::settings_pages::seams::Store;
use flea::{jsondoc::Json, ui_logic_settings_pages::Text};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::mpsc, time::Duration};

#[cfg(test)]
#[path = "close_tests.rs"]
mod close_tests;
#[cfg(test)]
#[path = "keep_own_tests.rs"]
mod keep_own_tests;
#[cfg(test)]
#[path = "store_read_tests.rs"]
mod read_tests;

#[path = "store_write.rs"]
pub(crate) mod write;

pub type Patches = Rc<RefCell<Vec<Json>>>;

pub struct SessionStore {
    pub document: Json,
    pub patches: Patches,
}

impl Store for SessionStore {
    fn document(&self) -> &Json {
        &self.document
    }
    fn write(&mut self, patch: &Json) -> Result<(), Text> {
        self.document = flea::uistate::patched(&self.document, patch)
            .map_err(|_| Text::Key("settings.error.not_saved"))?;
        self.patches.borrow_mut().push(patch.clone());
        Ok(())
    }
}

pub enum Update {
    Compositor(crate::compositor::Reading),
    // One footer sentence about the state file itself, by catalog key.
    Notice(&'static str),
    Loaded {
        document: Json,
        through: u64,
        saved: bool,
    },
    Failed {
        through: u64,
        keep: bool,
    },
    FavouriteFailed {
        through: u64,
        detail: String,
    },
    FavouriteCommitted {
        through: u64,
    },
}

impl Update {
    /// A compositor reading that only moves the corner, with Hyprland animating.
    #[cfg(test)]
    pub fn corner(corner: f32) -> Self {
        Self::Compositor(crate::compositor::Reading {
            corner,
            animations: true,
        })
    }
}

pub struct Worker {
    pub writes: mpsc::Sender<(u64, Json, Option<Json>)>,
    pub updates: async_channel::Receiver<Update>,
}

/// Closes once every write queued before the worker was dropped is on disk.
pub(super) struct Landed(pub(super) mpsc::Receiver<()>);

impl Landed {
    /// Call after dropping the worker, which ends its queue; true when every write landed by `until`.
    #[cfg(test)]
    pub(super) fn wait(self, until: std::time::Instant) -> bool {
        let left = until.saturating_duration_since(std::time::Instant::now());
        self.0.recv_timeout(left) == Err(mpsc::RecvTimeoutError::Disconnected)
    }
}

#[derive(PartialEq)]
enum ReadFailure {
    Missing,
    Unreadable,
    Invalid(String),
}

// Retry only failed fields, using any newer queued choice instead of resending an obsolete value.
pub(super) fn overlay_retry(retry: &mut Json, pending: &Json) {
    match (retry, pending) {
        (Json::Obj(fields), Json::Obj(changes)) => {
            for (key, value) in fields {
                if let Some((_, next)) = changes.iter().find(|(name, _)| name == key) {
                    overlay_retry(value, next);
                }
            }
        }
        (retry, pending) => *retry = pending.clone(),
    }
}

// A newer successful patch supersedes only the fields it wrote, including nested preference fields.
pub(super) fn unwritten(patch: &mut Json, written: &Json) {
    let (Json::Obj(fields), Json::Obj(changes)) = (patch, written) else {
        return;
    };
    fields.retain_mut(|(key, value)| {
        let Some((_, next)) = changes.iter().find(|(name, _)| name == key) else {
            return true;
        };
        if value.as_object().is_some() && next.as_object().is_some() {
            unwritten(value, next);
            value.as_object().is_some_and(|fields| !fields.is_empty())
        } else {
            false
        }
    });
}

// A reread keeps every per-window key and leaf as this window holds them, then every patch it still owes.
pub(super) fn keep_own<'a>(document: &mut Json, own: &Json, owed: impl Iterator<Item = &'a Json>) {
    use flea::ui_logic_settings_pages::uistate::{WINDOW_KEYS, WINDOW_LEAF_KEYS};
    if let Json::Obj(fields) = document {
        for key in WINDOW_KEYS {
            put(fields, key, own.get(key).cloned());
        }
        for (key, leaf) in WINDOW_LEAF_KEYS
            .iter()
            .filter_map(|joined| joined.split_once('.'))
        {
            let at = fields.iter().position(|(name, _)| name == key);
            let held = own.get(key).and_then(|group| group.get(leaf)).cloned();
            if let Some(at) = at {
                match &mut fields[at].1 {
                    Json::Obj(group) => put(group, leaf, held),
                    other => {
                        if let Some(held) = held {
                            *other = Json::Obj(vec![(leaf.to_owned(), held)]);
                        }
                    }
                }
            } else if let Some(held) = held {
                fields.push((key.to_owned(), Json::Obj(vec![(leaf.to_owned(), held)])));
            }
        }
    }
    for patch in owed {
        if let Ok(next) = flea::uistate::patched(document, patch) {
            *document = next;
        }
    }
}

// Sets one field where it stands, so a reread keeps the file's key order; None drops it.
fn put(fields: &mut Vec<(String, Json)>, key: &str, held: Option<Json>) {
    let at = fields.iter().position(|(name, _)| name == key);
    match (at, held) {
        (Some(at), Some(held)) => fields[at].1 = held,
        (Some(at), None) => drop(fields.remove(at)),
        (None, Some(held)) => fields.push((key.to_owned(), held)),
        (None, None) => {}
    }
}

// How often ui.json is read for another process's change while inotify cannot watch its folder.
const POLL: Duration = Duration::from_millis(200);

// The worker's one queue: the window's writes, forwarded, and a re-read whenever ui.json's folder changes.
enum Request {
    Write((u64, Json, Option<Json>)),
    Reread,
    // Every window-side sender is gone; the wake thread's sender alone would keep the queue open.
    Closed,
}

impl Worker {
    pub fn start() -> std::io::Result<Self> {
        let store = flea::uistore::Store::user().map_err(std::io::Error::other)?;
        Self::seeded(store, None).map(|(worker, _)| worker)
    }

    /// Starts from the document the window already opened on, so an unchanged file is not read again.
    pub(super) fn seeded(
        store: flea::uistore::Store,
        initial: Option<super::initial::Initial>,
    ) -> std::io::Result<(Self, Landed)> {
        Self::spawn(
            store.file().to_owned(),
            crate::window::startup::binary(),
            POLL,
            Some(store),
            initial,
            (|| {}, || {}),
        )
    }

    #[cfg(test)]
    pub fn at(path: PathBuf, binary: PathBuf) -> std::io::Result<Self> {
        Self::at_with(path, binary, POLL, || {}, || {})
    }

    #[cfg(test)]
    pub(super) fn at_with(
        path: PathBuf,
        binary: PathBuf,
        poll: Duration,
        before_watch: impl FnOnce() + Send + 'static,
        after_first_read: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::spawn(
            path,
            binary,
            poll,
            None,
            None,
            (before_watch, after_first_read),
        )
        .map(|(worker, _)| worker)
    }

    fn spawn(
        path: PathBuf,
        binary: PathBuf,
        poll: Duration,
        store: Option<flea::uistore::Store>,
        seed: Option<super::initial::Initial>,
        (before_watch, after_first_read): (
            impl FnOnce() + Send + 'static,
            impl FnOnce() + Send + 'static,
        ),
    ) -> std::io::Result<(Self, Landed)> {
        let (writes, queue) = mpsc::channel::<(u64, Json, Option<Json>)>();
        let (send, updates) = async_channel::unbounded();
        let corners = send.clone();
        let compositor = crate::compositor::Service::start(move |reading| {
            corners.send_blocking(Update::Compositor(reading)).is_ok()
        })?;
        let (requests, inbox) = mpsc::channel::<Request>();
        let forward = requests.clone();
        std::thread::Builder::new()
            .name("flea-settings-queue".into())
            .spawn(move || {
                for write in queue {
                    if forward.send(Request::Write(write)).is_err() {
                        return;
                    }
                }
                let _ = forward.send(Request::Closed);
            })?;
        let (writing, written) = mpsc::channel::<()>();
        std::thread::Builder::new()
            .name("flea-settings".into())
            .spawn(move || {
                let _compositor = compositor;
                let mut last = None;
                let mut through = 0;
                let mut read_failed = None;
                let mut established = false;
                let mut initial = true;
                let mut at_start = true;
                let mut after_first = Some(after_first_read);
                // A lock another process keeps refuses every save, so the window says so before its first read.
                if flea::uistore::lock_held_elsewhere(&path) {
                    let _ = send.send_blocking(Update::Notice("settings.error.save_session"));
                }
                before_watch();
                let dirs = crate::dirwake::DirWatch::file(&path).into_iter().collect();
                let wake = crate::dirwake::start("settings", dirs, poll, move || {
                    requests.send(Request::Reread).is_ok()
                })
                .map_err(|error| {
                    eprintln!("flea-gui: settings wake: {error}; changes wait for the poll")
                })
                .ok();
                if let Some(seed) = seed {
                    initial = !seed.is_current(&path);
                    established = seed.exists();
                    if seed.unreadable {
                        let _ = send.send_blocking(Update::Notice("settings.error.unreadable"));
                        // The failure the next read finds, so an unchanged broken file is reported once.
                        read_failed = read_document(&path).err().or(Some(ReadFailure::Unreadable));
                    }
                    at_start = false;
                }
                loop {
                    let launch = std::mem::take(&mut initial);
                    let request = if launch {
                        Request::Reread
                    } else if wake.is_some() {
                        match inbox.recv() {
                            Ok(request) => request,
                            Err(_) => break,
                        }
                    } else {
                        match inbox.recv_timeout(poll) {
                            Ok(request) => request,
                            Err(mpsc::RecvTimeoutError::Timeout) => Request::Reread,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    };
                    match request {
                        Request::Write((id, patch, operation)) => {
                            through = id;
                            let update = write::write(
                                store.as_ref(),
                                &binary,
                                &path,
                                &mut established,
                                through,
                                patch,
                                operation,
                            );
                            last = None;
                            // A closing window stops listening first; the writes behind this one still land.
                            let _ = send.send_blocking(update);
                        }
                        Request::Closed => break,
                        Request::Reread => {
                            let first = std::mem::take(&mut at_start);
                            let result = match read_document(&path) {
                                Ok(None) if established => Err(ReadFailure::Missing),
                                result => result,
                            };
                            let body = match result {
                                Ok(body) => body,
                                Err(failure) => {
                                    established = true;
                                    // The first read is the one the window opened on, so it opened on the defaults.
                                    let key = if first {
                                        "settings.error.unreadable"
                                    } else {
                                        "settings.error.favourites_unread"
                                    };
                                    if read_failed.as_ref() != Some(&failure) {
                                        let _ = send.send_blocking(Update::Notice(key));
                                        read_failed = Some(failure);
                                    }
                                    continue;
                                }
                            };
                            established |= body.is_some();
                            let recovered = read_failed.take().is_some();
                            if body == last && !recovered {
                                continue;
                            }
                            last = body.clone();
                            wake.iter().for_each(crate::dirwake::DirWake::found_change);
                            let Some(body) = body else { continue };
                            let document = flea::uistate::from_file(&body);
                            // Only Closed ends the queue: writes may still wait behind this read.
                            let _ = send.send_blocking(Update::Loaded {
                                document,
                                through,
                                saved: false,
                            });
                            if first && let Some(after_first) = after_first.take() {
                                after_first();
                            }
                        }
                    }
                }
                // A closing window waits for the writes alone, never for the wake or the compositor socket below.
                drop(writing);
            })?;
        Ok((Self { writes, updates }, Landed(written)))
    }
}

fn read_document(path: &std::path::Path) -> Result<Option<String>, ReadFailure> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ReadFailure::Unreadable),
        Ok(_) => {}
    }
    // The core's own bound, so a file the core reads is never one the window calls unreadable.
    let body = flea::backend::regfile::read_text(path, flea::uistore::MAX_BYTES)
        .map_err(|_| ReadFailure::Unreadable)?;
    if flea::jsondoc::parse(&body)
        .ok()
        .is_none_or(|value| value.as_object().is_none())
    {
        return Err(ReadFailure::Invalid(body));
    }
    Ok(Some(body))
}
