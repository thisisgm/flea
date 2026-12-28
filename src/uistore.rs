// Where ui.json lives and the one way it is rewritten: the lock, the re-read, the temp and the rename.
use crate::jsondoc::{self, Json};
use crate::oflags::{O_NOFOLLOW, O_NONBLOCK};
use crate::uischema;
use crate::uistate;
use crate::userfile;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "uistore_io.rs"]
mod io;

pub(crate) use io::read_write_target;
use io::{read_state, replace_after, write_target, Target};

const DIR: &str = "flea";
const FILE: &str = "ui.json";
const LOCK: &str = "ui.json.lock";
const LEGACY: &str = "view.json";
// What every refusal to touch ui.json leaves behind, named in the message.
const STATE_NOT_WRITTEN: &str = "the state file was not written";

// The state file is one user's, so it is created owner-only in the open() call and never chmod'd after.
const OWNER_ONLY_FILE: u32 = 0o600;
const OWNER_ONLY_DIR: u32 = 0o700;

// Far past any file Flea writes (it caps every map), so a hand-made file of any size it can parse still loads.
pub const MAX_BYTES: u64 = 64 << 20;
// Far past one Flea's own hold, its sync_all included; a holder past it is stuck, and a caller goes on without the lock.
pub const LOCK_WAIT: Duration = Duration::from_secs(2);
// The longest pause between tries, so a lock freed mid-wait is taken within a frame or so.
const LOCK_PAUSE_MAX: Duration = Duration::from_millis(20);

// The one shared update path both front ends go through, and the paths it works on.
#[derive(Clone)]
pub struct Store {
    file: PathBuf,
    lock: PathBuf,
    legacy: PathBuf,
}

#[derive(Debug)]
pub(crate) enum LockError {
    Busy(String),
    Other(String),
}

impl LockError {
    fn message(self) -> String {
        match self {
            Self::Busy(message) | Self::Other(message) => message,
        }
    }
}

pub(crate) struct LockedStore<'a> {
    store: &'a Store,
    lock: Option<fs::File>,
}

impl LockedStore<'_> {
    fn release(&mut self) -> std::io::Result<()> {
        self.lock.take().map_or(Ok(()), |file| unlock(&file))
    }

    pub(crate) fn read(&self) -> Json {
        self.store.read()
    }

    pub(crate) fn write(&self, state: &Json) -> Result<(), String> {
        self.store.write(state)
    }
}

impl Drop for LockedStore<'_> {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

impl Store {
    pub fn user() -> Result<Store, String> {
        Ok(Store::at(&state_home()?, &userfile::config_home()?))
    }

    pub fn at(state_dir: &Path, config_dir: &Path) -> Store {
        Store {
            file: state_dir.join(DIR).join(FILE),
            lock: state_dir.join(DIR).join(LOCK),
            legacy: config_dir.join(DIR).join(LEGACY),
        }
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    #[cfg(test)]
    pub fn lock_file(&self) -> &Path {
        &self.lock
    }

    #[cfg(test)]
    pub fn legacy(&self) -> &Path {
        &self.legacy
    }

    // Never fails, so a front end can read it before first paint without a branch for a broken file.
    pub fn read(&self) -> Json {
        self.read_checked().0
    }

    // The same read, and whether a ui.json that is there was read as the defaults because it could not be.
    pub fn read_checked(&self) -> (Json, bool) {
        if let Ok(text) = read_state(self.file()) {
            return match crate::persistdoc::parse(&text, crate::persistdoc::ui) {
                Ok(found) => (uistate::from_document(&found), false),
                Err(_) => (uischema::defaults(), true),
            };
        }
        // A ui.json that is there is the state file even when its bytes cannot be read, so 0.1.3's
        // view.json is read only while there is no ui.json at all.
        if fs::symlink_metadata(&self.file).is_ok() {
            return (uischema::defaults(), true);
        }
        match read_state(&self.legacy) {
            Ok(text) => (uistate::from_view_json(&text), false),
            Err(_) => (uischema::defaults(), false),
        }
    }

    // Whether this file's saves are refused for now, because another process keeps its lock past LOCK_WAIT.
    pub fn held_elsewhere(&self) -> bool {
        lock_held_elsewhere(&self.file)
    }

    // The lock is held across the re-read, the validation, the merge, the temp write and the rename,
    // so a second Flea cannot land between this one's read and its write.
    pub fn update(&self, patch: &Json) -> Result<Json, String> {
        self.transform(|state| uistate::patched(state, patch))
    }

    /// GUI preference writes preserve the CLI shelf switch's side effect.
    pub fn update_preferences(&self, patch: &Json) -> Result<Json, String> {
        let mut shelf_enabled = false;
        let state = self.transform(|state| {
            shelf_enabled = crate::shelfplugin::enabled(state);
            uistate::patched(state, patch)
        })?;
        crate::shelfplugin::changed(shelf_enabled, &state);
        Ok(state)
    }

    pub fn transform(
        &self,
        change: impl FnOnce(&Json) -> Result<Json, String>,
    ) -> Result<Json, String> {
        let mut locked = self.locked()?;
        let next = change(&locked.read())?;
        locked.write(&next)?;
        locked.release().map_err(|e| {
            format!(
                "{} could not be unlocked ({:?})",
                self.lock.display(),
                e.kind()
            )
        })?;
        Ok(next)
    }

    // Keep this guard alive through any on-disk work paired with a state write.
    pub(crate) fn locked(&self) -> Result<LockedStore<'_>, String> {
        self.locked_with_status().map_err(LockError::message)
    }

    pub(crate) fn locked_with_status(&self) -> Result<LockedStore<'_>, LockError> {
        let dir = self.file.parent().ok_or_else(|| {
            LockError::Other(format!(
                "{} has no directory to write in",
                self.file.display()
            ))
        })?;
        make_dir(dir).map_err(LockError::Other)?;
        let lock = take_lock_with_status(&self.lock)?;
        Ok(LockedStore {
            store: self,
            lock: Some(lock),
        })
    }

    // Before the window, because the window reads this file with its own FileView and applies no
    // schema of its own: an empty patch rewrites a document this can read through the same per-key
    // validation a patch gets, so a refused value cannot be what the first paint draws, while one it
    // cannot read is left alone and reads as the full default shape on both sides. It is also where
    // 0.1.3's view.json becomes ui.json, since read() falls back to it only while ui.json is absent.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn settle(&self) -> Result<(), String> {
        self.settled_state().map(|_| ())
    }

    pub fn settle_and_read(&self) -> (Json, Option<String>) {
        match self.settled_state() {
            Ok(state) => (state, None),
            Err(error) => (self.read(), Some(error)),
        }
    }

    fn settled_state(&self) -> Result<Json, String> {
        match fs::symlink_metadata(&self.file) {
            Ok(here) if !here.is_symlink() && !here.is_dir() => {
                if let Some(state) = self.unchanged_state() {
                    return Ok(state);
                }
            }
            Err(_) if fs::symlink_metadata(&self.legacy).is_err() => {
                return Ok(uischema::defaults())
            }
            _ => {}
        }
        self.update(&Json::Obj(Vec::new()))
    }

    // Reuse the parsed state when launch can skip the lock, sync and rename.
    fn unchanged_state(&self) -> Option<Json> {
        // Failed reads retain defaults and leave the file in place for the first save.
        let Ok(text) = read_state(self.file()) else {
            return Some(uischema::defaults());
        };
        let Ok(doc) = crate::persistdoc::parse(&text, crate::persistdoc::ui) else {
            return Some(uischema::defaults());
        };
        let state = uistate::from_document(&doc);
        // Equal documents need no migration, so nothing is rendered to compare; the first save settles the spelling.
        (doc == state).then_some(state)
    }

    // Anything but a JSON object (not text, not a file) is kept as ui.json.broken and replaced; a foreign or newer object is refused.
    fn write(&self, value: &Json) -> Result<(), String> {
        let bad = match write_target(&self.file)? {
            Target::Missing => false,
            Target::Bad => true,
            Target::Text(text) => match jsondoc::parse(&text) {
                Ok(found) if found.as_object().is_some() => {
                    crate::persistdoc::parse(&text, crate::persistdoc::ui).map_err(|why| {
                        format!(
                            "{}: {}; file was left unchanged, so {STATE_NOT_WRITTEN}",
                            self.file.display(),
                            why
                        )
                    })?;
                    false
                }
                _ => true,
            },
        };
        replace_after(&self.file, &jsondoc::render(value), || {
            if bad {
                self.set_aside()
            } else {
                Ok(())
            }
        })
    }

    // Hard-linked, never copied or moved, so any bytes or file kind are kept unread and ui.json keeps its name until the swap.
    fn set_aside(&self) -> Result<(), String> {
        let backup = self.file.with_file_name("ui.json.broken");
        match fs::symlink_metadata(&backup) {
            Ok(meta) if meta.is_symlink() => {
                return Err(format!(
                    "{} is a symbolic link, so {STATE_NOT_WRITTEN}",
                    backup.display()
                ))
            }
            Ok(meta) if meta.is_dir() => {
                return Err(format!(
                    "{} is not a regular file, so {STATE_NOT_WRITTEN}",
                    backup.display()
                ))
            }
            _ => {}
        }
        let link = PathBuf::from(format!("{}.{}.tmp", backup.display(), std::process::id()));
        let _ = fs::remove_file(&link);
        let kept = keep_backup_with(&self.file, &link, &backup, |source, link| {
            fs::hard_link(source, link)
        });
        // A rename onto the name that already holds this file does nothing, so the link is removed either way.
        let _ = fs::remove_file(&link);
        kept.map_err(|e| {
            format!(
                "{} could not be kept as {} through {} ({:?}), so {STATE_NOT_WRITTEN}",
                self.file.display(),
                backup.display(),
                link.display(),
                e.kind()
            )
        })?;
        // The backup must survive a crash before the new file takes the old one's name.
        let dir = backup.parent().ok_or("ui.json.broken has no directory")?;
        fs::File::open(dir)
            .and_then(|file| file.sync_all())
            .map_err(|e| {
                format!(
                    "{} backup could not be synced ({:?}); {STATE_NOT_WRITTEN}",
                    backup.display(),
                    e.kind()
                )
            })
    }
}

// protected_hardlinks or filesystems without hard links refuse link(); rename still keeps the backup.
fn keep_backup_with(source: &Path, link: &Path, backup: &Path, link_file: impl FnOnce(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<()> {
    match link_file(source, link) {
        Err(e) if matches!(e.kind(), std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::Unsupported) => fs::rename(source, backup),
        linked => linked.and_then(|()| fs::rename(link, backup)),
    }
}

// Whether another process keeps the ui.json lock past LOCK_WAIT, so a window can say its changes are not saved.
pub fn lock_held_elsewhere(state_file: &Path) -> bool {
    let lock = state_file.with_file_name(LOCK);
    // O_NONBLOCK, because a read-only open of a fifo left at the lock's path waits for a writer.
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    opts.custom_flags(O_NOFOLLOW | O_NONBLOCK);
    match opts.open(&lock) {
        Ok(file) => matches!(wait_for_lock(&file), Ok(false)),
        Err(_) => false,
    }
}

pub(crate) fn state_home() -> Result<PathBuf, String> {
    Ok(state_dir(
        userfile::env_dir("XDG_STATE_HOME"),
        &userfile::home()?,
    ))
}

// The environment is read by the caller above and never here, so the rule can be tested without
// mutating a process-wide variable that another test in this binary is reading at the same time.
fn state_dir(from_env: Option<PathBuf>, home: &Path) -> PathBuf {
    from_env.unwrap_or_else(|| home.join(".local").join("state"))
}

pub(crate) fn make_dir(dir: &Path) -> Result<(), String> {
    let mut db = fs::DirBuilder::new();
    db.recursive(true);
    #[cfg(unix)]
    db.mode(OWNER_ONLY_DIR);
    db.create(dir)
        .map_err(|e| format!("{} could not be created ({:?})", dir.display(), e.kind()))
}

// flock(2), advisory and cross-process, released on close or death, and waited for only LOCK_WAIT so a stuck holder stops nothing.
pub(crate) fn take_lock(path: &Path) -> Result<fs::File, String> {
    take_lock_with_status(path).map_err(LockError::message)
}

fn take_lock_with_status(path: &Path) -> Result<fs::File, LockError> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    opts.mode(OWNER_ONLY_FILE).custom_flags(O_NOFOLLOW);
    let file = opts
        .open(path)
        .map_err(|e| {
            LockError::Other(format!(
                "{} could not be opened as the ui.json lock ({:?})",
                path.display(),
                e.kind()
            ))
        })?;
    match wait_for_lock(&file) {
        Ok(true) => Ok(file),
        Ok(false) => Err(LockError::Busy(format!(
            "{} stayed locked by another process for {} s",
            path.display(),
            LOCK_WAIT.as_secs()
        ))),
        Err(e) => Err(LockError::Other(format!(
            "{} could not be locked ({:?})",
            path.display(),
            e.kind()
        ))),
    }
}

// Retries the non-blocking flock until LOCK_WAIT, starting at 1 ms so an ordinary hold costs about what it lasts.
pub(crate) fn wait_for_lock(file: &fs::File) -> std::io::Result<bool> {
    let deadline = Instant::now() + LOCK_WAIT;
    let mut pause = Duration::from_millis(1);
    loop {
        if try_lock_exclusive(file)? {
            return Ok(true);
        }
        let now = Instant::now();
        if now >= deadline {
            return Ok(false);
        }
        std::thread::sleep(pause.min(deadline - now));
        pause = (pause * 2).min(LOCK_PAUSE_MAX);
    }
}

// File::lock is flock(2) LOCK_EX on Linux, the call earlier releases make, so the two exclude each other.
#[allow(dead_code)]
pub(crate) fn lock_exclusive(file: &fs::File) -> std::io::Result<()> {
    file.lock()
}

// File::try_lock is flock(2) LOCK_EX | LOCK_NB; true is locked, false is held elsewhere.
pub fn try_lock_exclusive(file: &fs::File) -> std::io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(fs::TryLockError::WouldBlock) => Ok(false),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

pub(crate) fn unlock(file: &fs::File) -> std::io::Result<()> {
    file.unlock()
}

// AGENTS.md "Predictable path writes": unlink this pid's own leftover, create exclusively, rename last; only the binary calls it.
#[allow(dead_code)]
pub(crate) fn replace(path: &Path, text: &str) -> Result<(), String> {
    replace_after(path, text, || Ok(()))
}

#[cfg(test)]
#[path = "uistore_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "uistore_bad_tests.rs"]
mod bad_tests;

#[cfg(test)]
#[path = "uistore_lock_tests.rs"]
mod lock_tests;

#[cfg(test)]
#[path = "uistore_settle_tests.rs"]
mod settle_tests;
