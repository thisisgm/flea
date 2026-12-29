//! Native Windows event-driven directory watcher matching `dirwake`.
//! Blocks with `INFINITE` timeout (0% idle CPU) when all watched directories are armed via
//! `FindFirstChangeNotificationW`, and falls back to exponential backoff only when a watch is missing.

use crate::backoff::Backoff;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
    FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE,
};

#[derive(Default)]
pub(crate) enum MountEvents {
    #[default]
    Off,
    Kernel(flea::mount_table::MountWatch),
}

struct SendHandle(usize);
impl SendHandle {
    fn from_handle(h: HANDLE) -> Self {
        Self(h as usize)
    }
    fn raw(&self) -> HANDLE {
        self.0 as HANDLE
    }
}

#[must_use = "dropping the handle stops the wakes"]
pub(crate) struct DirWake {
    stopped: Arc<AtomicBool>,
    stop_event: SendHandle,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DirWake {
    pub(crate) fn found_change(&self) {}
}

impl Drop for DirWake {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if !self.stop_event.raw().is_null() {
            unsafe { SetEvent(self.stop_event.raw()) };
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        if !self.stop_event.raw().is_null() {
            unsafe { CloseHandle(self.stop_event.raw()) };
        }
    }
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct DirWatch {
    pub dir: PathBuf,
    pub filter: Option<OsString>,
}

impl From<PathBuf> for DirWatch {
    fn from(dir: PathBuf) -> Self {
        Self { dir, filter: None }
    }
}

impl DirWatch {
    pub(crate) fn file(path: &Path) -> Option<Self> {
        let dir = path.parent()?.to_path_buf();
        let filter = Some(path.file_name()?.to_os_string());
        Some(Self { dir, filter })
    }
}

pub(crate) fn start<F>(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    wake: F,
) -> io::Result<DirWake>
where
    F: FnMut() -> bool + Send + 'static,
{
    start_mounts(name, dirs, tick, wake, MountEvents::Off)
}

pub(crate) fn start_events<F>(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    wake: F,
) -> io::Result<DirWake>
where
    F: FnMut(bool) -> bool + Send + 'static,
{
    start_inner(name, dirs, tick, wake, MountEvents::Off)
}

pub(crate) fn start_mounts<F>(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    mut wake: F,
    mounts: MountEvents,
) -> io::Result<DirWake>
where
    F: FnMut() -> bool + Send + 'static,
{
    start_inner(name, dirs, tick, move |_| wake(), mounts)
}

/// A watched file's size and modification time; None while it is missing.
type Stamp = Option<(u64, Option<std::time::SystemTime>)>;

fn stamp(file: &Path) -> Stamp {
    let meta = file.metadata().ok()?;
    Some((meta.len(), meta.modified().ok()))
}

/// One folder, and the files in it that matter when not all of them do. The notification names no file, so
/// each one's stamp says whether it was the one that changed.
struct Folder {
    dir: PathBuf,
    files: Option<Vec<(PathBuf, Stamp)>>,
}

impl Folder {
    fn gather(watches: Vec<DirWatch>) -> Vec<Self> {
        let mut folders: Vec<Self> = Vec::new();
        for DirWatch { dir, filter } in watches {
            let at = folders
                .iter()
                .position(|folder| folder.dir == dir)
                .unwrap_or_else(|| {
                    folders.push(Self {
                        dir: dir.clone(),
                        files: Some(Vec::new()),
                    });
                    folders.len() - 1
                });
            match (filter, &mut folders[at].files) {
                (None, files) => *files = None,
                (Some(name), Some(files)) => {
                    let file = dir.join(name);
                    let now = stamp(&file);
                    files.push((file, now));
                }
                (Some(_), None) => {}
            }
        }
        folders
    }

    /// Whether a notification for this folder concerns anything watched in it.
    fn concerned(&mut self) -> bool {
        let Some(files) = &mut self.files else {
            return true;
        };
        files.iter_mut().fold(false, |changed, (file, last)| {
            let now = stamp(file);
            changed | (std::mem::replace(last, now) != now)
        })
    }
}

/// Nearest existing directory at or above `dir`, so a missing config folder still arms a kernel watch
/// instead of falling back to a polling loop.
fn existing_ancestor(dir: &Path) -> Option<(&Path, bool)> {
    if dir.is_dir() {
        return Some((dir, true));
    }
    let mut cur = dir.parent();
    while let Some(p) = cur {
        if p.is_dir() {
            return Some((p, false));
        }
        cur = p.parent();
    }
    None
}

/// The handles to wait on, the folder behind each one after the stop event, whether every handle is
/// armed, and whether any watch is currently watching a parent placeholder until the target appears.
fn arm_watches(
    folders: &[Folder],
    stop: HANDLE,
    flags: u32,
) -> (Vec<HANDLE>, Vec<usize>, bool, bool) {
    let mut handles: Vec<HANDLE> = Vec::with_capacity(1 + folders.len().min(32));
    let mut armed = Vec::new();
    if !stop.is_null() {
        handles.push(stop);
    }
    let mut all_armed = true;
    let mut has_placeholder = false;
    for (at, Folder { dir, .. }) in folders.iter().enumerate().take(32) {
        let Some((watch_dir, exact)) = existing_ancestor(dir) else {
            all_armed = false;
            continue;
        };
        let wide: Vec<u16> = OsStr::new(watch_dir).encode_wide().chain(Some(0)).collect();
        let h = unsafe { FindFirstChangeNotificationW(wide.as_ptr(), 0, flags) };
        if h != INVALID_HANDLE_VALUE && !h.is_null() {
            handles.push(h);
            armed.push(at);
            if !exact {
                has_placeholder = true;
            }
        } else {
            all_armed = false;
        }
    }
    (handles, armed, all_armed, has_placeholder)
}

fn start_inner(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    mut wake: impl FnMut(bool) -> bool + Send + 'static,
    mut mounts: MountEvents,
) -> io::Result<DirWake> {
    let stopped = Arc::new(AtomicBool::new(false));
    let stop_raw = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    let stop_event = SendHandle::from_handle(stop_raw);
    let stop_bg = stopped.clone();
    let stop_worker = SendHandle::from_handle(stop_raw);

    let thread = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let flags = FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_LAST_WRITE
                | FILE_NOTIFY_CHANGE_ATTRIBUTES;

            let mut folders = Folder::gather(dirs);

            let has_stop = !stop_worker.raw().is_null();
            let first_dir_idx = usize::from(has_stop);
            let (mut handles, mut armed, mut all_armed, mut has_placeholder) =
                arm_watches(&folders, stop_worker.raw(), flags);
            let mut backoff = Backoff::new(tick.max(Duration::from_millis(500)));

            while !stop_bg.load(Ordering::Acquire) {
                let wait_ms = if all_armed {
                    // Every directory (or its nearest existing ancestor) has a kernel watch: sleep at 0% CPU.
                    INFINITE
                } else {
                    backoff.wait().as_millis().min(u32::MAX as u128 - 1) as u32
                };

                let wait = if handles.is_empty() {
                    let sleep_for = if wait_ms == INFINITE {
                        Duration::from_secs(60)
                    } else {
                        Duration::from_millis(wait_ms as u64)
                    };
                    std::thread::sleep(sleep_for);
                    WAIT_TIMEOUT
                } else {
                    unsafe {
                        WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, wait_ms)
                    }
                };
                if stop_bg.load(Ordering::Acquire) {
                    break;
                }
                if has_stop && wait == WAIT_OBJECT_0 {
                    break;
                }

                let mut event = false;
                if wait >= WAIT_OBJECT_0 + first_dir_idx as u32
                    && wait < WAIT_OBJECT_0 + handles.len() as u32
                {
                    let idx = (wait - WAIT_OBJECT_0) as usize;
                    // Armed again before the stamps are read, so a write between the two still notifies.
                    unsafe { FindNextChangeNotification(handles[idx]) };
                    let folder_idx = armed[idx - first_dir_idx];
                    if has_placeholder && folders[folder_idx].dir.is_dir() {
                        for &h in &handles[first_dir_idx..] {
                            unsafe { FindCloseChangeNotification(h) };
                        }
                        (handles, armed, all_armed, has_placeholder) =
                            arm_watches(&folders, stop_worker.raw(), flags);
                    }
                    if !folders[folder_idx].concerned() {
                        continue;
                    }
                    backoff.reset();
                    event = true;
                } else {
                    // Timeout: retry arming any missing watches and check mount changes.
                    if !all_armed {
                        for &h in &handles[first_dir_idx..] {
                            unsafe { FindCloseChangeNotification(h) };
                        }
                        (handles, armed, all_armed, has_placeholder) =
                            arm_watches(&folders, stop_worker.raw(), flags);
                    }
                    if let MountEvents::Kernel(ref mut mw) = mounts {
                        if mw.changed(0) {
                            event = true;
                        }
                    }
                    backoff.grow();
                }

                // Only wake the consumer when an actual event happened or a watch is missing.
                if event || !all_armed {
                    if !wake(event) {
                        break;
                    }
                }
            }

            for &h in &handles[first_dir_idx..] {
                unsafe { FindCloseChangeNotification(h) };
            }
        })?;
    Ok(DirWake {
        stopped,
        stop_event,
        thread: Some(thread),
    })
}

#[cfg(test)]
#[test]
fn only_a_named_file_concerns_its_watch() {
    let dir = std::env::temp_dir().join(format!("flea-dirwake-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let named = dir.join("ui.json");
    let mut one = Folder::gather(DirWatch::file(&named).into_iter().collect());
    std::fs::write(dir.join("recent.json"), "[]").unwrap();
    assert!(!one[0].concerned());
    std::fs::write(&named, "{}").unwrap();
    assert!(one[0].concerned());
    assert!(!one[0].concerned());
    let both = DirWatch::file(&named)
        .into_iter()
        .chain([dir.clone().into()])
        .collect();
    let mut all = Folder::gather(both);
    assert!(all.len() == 1 && all[0].concerned());
    std::fs::remove_dir_all(&dir).unwrap();
}
