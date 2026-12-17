//! Settings writes use the core CLI's locked merge; re-reads and child processes stay off the UI thread.
use crate::g2::settings_pages::seams::Store;
use flea::{jsondoc::Json, ui_logic_settings_pages::Text};
use std::{cell::RefCell, path::PathBuf, process::Command, rc::Rc, sync::mpsc, time::Duration};

#[cfg(test)]
#[path = "keep_own_tests.rs"]
mod keep_own_tests;
#[cfg(test)]
#[path = "store_read_tests.rs"]
mod read_tests;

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
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let state = std::env::var_os("XDG_STATE_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/state"));
        Self::at(state.join("flea/ui.json"), crate::window::startup::binary())
    }

    pub fn at(path: PathBuf, binary: PathBuf) -> std::io::Result<Self> {
        Self::at_with(path, binary, POLL, || {}, || {})
    }

    pub(super) fn at_with(
        path: PathBuf,
        binary: PathBuf,
        poll: Duration,
        before_watch: impl FnOnce() + Send + 'static,
        after_first_read: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<Self> {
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
                if flea::uistore::lock_held_elsewhere(&path)
                    && send
                        .send_blocking(Update::Notice("settings.error.save_session"))
                        .is_err()
                {
                    return;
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
                            let (mode, value) = match &operation {
                                Some(op) => ("--favourites", op),
                                None => ("--ui-state", &patch),
                            };
                            let output = Command::new(&binary)
                                .args([mode, flea::jsondoc::render(value).trim_end()])
                                .output();
                            let rename = operation.as_ref().is_some_and(|op| {
                                op.get("op").and_then(Json::as_str) == Some("rename")
                            });
                            let document = output
                                .as_ref()
                                .ok()
                                .filter(|o| o.status.success())
                                .and_then(|o| {
                                    // Another window may have saved after rename released the file lock.
                                    if rename {
                                        let body = read_document(&path).ok().flatten()?;
                                        return Some(flea::uistate::from_file(&body));
                                    }
                                    // Sample response: {"places":{"favourites":[{"label":"Personal","path":"smb://host/share/"}]}}.
                                    flea::jsondoc::parse(&String::from_utf8_lossy(&o.stdout)).ok()
                                })
                                .filter(|document| {
                                    operation.is_none()
                                        || document
                                            .get("places")
                                            .and_then(|places| places.get("favourites"))
                                            .and_then(Json::as_array)
                                            .is_some()
                                });
                            established |=
                                output.as_ref().is_ok_and(|output| output.status.success());
                            let update = match document {
                                Some(document) => Update::Loaded {
                                    document,
                                    through,
                                    saved: operation.is_none(),
                                },
                                None if operation.is_some()
                                    && output
                                        .as_ref()
                                        .is_ok_and(|output| output.status.success()) =>
                                {
                                    Update::FavouriteCommitted { through }
                                }
                                None if operation.is_some() => Update::FavouriteFailed {
                                    through,
                                    detail: output.as_ref().ok().map_or_else(
                                        String::new,
                                        |output| {
                                            // Sample stderr: "flea: /fixture/ui.json could not be read, so no settings were written\n".
                                            let stderr = String::from_utf8_lossy(&output.stderr);
                                            let line =
                                                stderr.lines().next().unwrap_or_default().trim();
                                            line.strip_prefix("flea: ").unwrap_or(line).into()
                                        },
                                    ),
                                },
                                None => Update::Failed {
                                    through,
                                    keep: operation.is_none(),
                                },
                            };
                            last = None;
                            if send.send_blocking(update).is_err() {
                                break;
                            }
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
                            let Some(body) = body else { continue };
                            let document = flea::uistate::from_file(&body);
                            if send
                                .send_blocking(Update::Loaded {
                                    document,
                                    through,
                                    saved: false,
                                })
                                .is_err()
                            {
                                break;
                            }
                            if first {
                                if let Some(after_first) = after_first.take() {
                                    after_first();
                                }
                            }
                        }
                    }
                }
            })?;
        Ok(Self { writes, updates })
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
