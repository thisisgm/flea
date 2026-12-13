use crate::backend::events::Event;
use crate::backend::events::Sender;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};

// Inotify never delivers a remote change, so the open network folder is re-statted here.
pub const POLL_SECS: u64 = 5;
// One poll's classify plus stat waits this long, then the path is skipped so later folders still poll.
const STAT_TIMEOUT_SECS: u64 = 10;
// A skipped path is tried again after this long, so a recovered share resumes without a restart.
const WEDGED_TTL_SECS: u64 = 60;

// Sample input: "network" and "phone" poll, "" and "usb" never do.
pub fn polls(class: &str) -> bool {
    class == "network" || class == "phone"
}

// Sample input: "/media/nas" answers its symlink mtime, a vanished path answers 0.
fn stat_mtime(path: &Path) -> i64 {
    std::fs::symlink_metadata(path)
        .map(|m| std::os::unix::fs::MetadataExt::mtime(&m))
        .unwrap_or(0)
}

// Sample input: state (open, 5) with a stat of open at 6 sends, with a stat of another path drops.
fn apply(state: &mut (PathBuf, i64), stat_path: &Path, mtime: i64) -> Option<PathBuf> {
    if *stat_path != state.0 {
        return None;
    }
    if state.1 == 0 {
        state.1 = mtime;
        return None;
    }
    if mtime != state.1 {
        state.1 = mtime;
        return Some(state.0.clone());
    }
    None
}

// One mark per dead path with its helper's return flag, so a blocked helper holds its wedge past the TTL.
type Classify = Arc<dyn Fn(&Path) -> &'static str + Send + Sync>;
type Stat = Arc<dyn Fn(&Path) -> i64 + Send + Sync>;
type Wedged = Arc<Mutex<HashMap<PathBuf, (Instant, Arc<AtomicBool>)>>>;

// Sample input: stub class "network" with stub mtime 7 answers Some(("network", 7)), a stub blocked on a channel answers None past 50 ms.
fn classify_and_stat_under_deadline(
    path: &Path,
    classify: Classify,
    stat: Stat,
    timeout: Duration,
) -> (Option<(&'static str, i64)>, Arc<AtomicBool>) {
    let done = Arc::new(AtomicBool::new(false));
    let back = Arc::clone(&done);
    let (over, rx) = std::sync::mpsc::channel();
    let owned = path.to_path_buf();
    if std::thread::Builder::new()
        .name("flea-watchpoll-stat".into())
        .spawn(move || {
            let class = classify(&owned);
            // A class no poll wants costs no stat, so a local folder never waits on its own mtime.
            let mtime = if polls(class) { stat(&owned) } else { 0 };
            back.store(true, Ordering::Relaxed);
            let _ = over.send((class, mtime));
        })
        .is_err()
    {
        // No helper runs, so the mark this failure may take is already releasable.
        done.store(true, Ordering::Relaxed);
        return (None, done);
    }
    (rx.recv_timeout(timeout).ok(), done)
}

// Sample input: open /live with no wedge stats and baselines, open /dead already wedged stats nothing.
fn poll_once(
    open: &Path,
    state: &Mutex<(PathBuf, i64)>,
    wedged: &Wedged,
    classify: &Classify,
    stat: &Stat,
    timeout: Duration,
    tx: &Sender<Event>,
) -> bool {
    {
        let mut wedged = wedged.lock().unwrap_or_else(|p| p.into_inner());
        // A helper still out keeps its mark past the TTL, so one dead path holds one thread.
        wedged.retain(|_, (t, done)| {
            t.elapsed() < Duration::from_secs(WEDGED_TTL_SECS) || !done.load(Ordering::Relaxed)
        });
        if wedged.contains_key(open) {
            return true;
        }
    }
    // Classify runs beside the stat under the one deadline, so a wedged lookup never parks the thread.
    let (answered, done) =
        classify_and_stat_under_deadline(open, Arc::clone(classify), Arc::clone(stat), timeout);
    match answered {
        None => {
            wedged
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(open.to_path_buf(), (Instant::now(), done));
        }
        Some((class, mtime)) => {
            if !polls(class) {
                return false;
            }
            let send = {
                let mut held = state.lock().unwrap_or_else(|p| p.into_inner());
                apply(&mut held, open, mtime)
            };
            // A live answer clears the mark, so a recovered share resumes without a restart.
            wedged
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(open);
            if send.is_some() {
                let _ = tx.send(Event::PollChanged(open.to_path_buf()));
            }
        }
    }
    true
}

struct Folder {
    state: Mutex<(PathBuf, i64)>,
    local: AtomicBool,
}

impl Folder {
    fn new(path: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((path, 0)),
            local: AtomicBool::new(false),
        })
    }

    fn close(&self) {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .0
            .clear();
    }
}

#[derive(Default)]
struct Watched {
    open: Option<Arc<Folder>>,
    children: HashMap<PathBuf, Arc<Folder>>,
    changed: bool,
    stopped: bool,
}

impl Watched {
    fn folders(&self) -> Vec<Arc<Folder>> {
        self.open
            .iter()
            .chain(self.children.values())
            .cloned()
            .collect()
    }

    fn clear(&mut self) {
        for folder in self
            .open
            .take()
            .into_iter()
            .chain(self.children.drain().map(|(_, v)| v))
        {
            folder.close();
        }
    }
}

// Local folders are classified once per registration, then skipped even beside a remote child.
fn poll_round(
    folders: &[Arc<Folder>],
    wedged: &Wedged,
    classify: &Classify,
    stat: &Stat,
    timeout: Duration,
    tx: &Sender<Event>,
) -> bool {
    let mut active = false;
    for folder in folders {
        if folder.local.load(Ordering::Relaxed) {
            continue;
        }
        let path = folder
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .0
            .clone();
        if !path.as_os_str().is_empty() {
            let remote = poll_once(&path, &folder.state, wedged, classify, stat, timeout, tx);
            folder.local.store(!remote, Ordering::Relaxed);
            active |= remote;
        }
    }
    active
}

type Schedule = Arc<(Mutex<Watched>, Condvar)>;

pub struct Poller {
    schedule: Schedule,
    startup: super::lazy::Lazy<()>,
}

impl Poller {
    pub fn new(tx: Sender<Event>) -> Self {
        Self::with_hooks(tx, super::extclass::classify, stat_mtime)
    }

    fn with_hooks(
        tx: Sender<Event>,
        classify: impl Fn(&Path) -> &'static str + Send + Sync + 'static,
        stat: impl Fn(&Path) -> i64 + Send + Sync + 'static,
    ) -> Self {
        Self::with_interval(
            tx,
            Arc::new(classify),
            Arc::new(stat),
            Duration::from_secs(POLL_SECS),
        )
    }

    fn with_interval(
        tx: Sender<Event>,
        classify: Classify,
        stat: Stat,
        interval: Duration,
    ) -> Self {
        let schedule: Schedule = Arc::default();
        let shared = Arc::clone(&schedule);
        let startup = super::lazy::Lazy::new(move || {
            let thread = std::thread::Builder::new()
                .name("flea-watchpoll".into())
                .spawn(move || {
                    run(&shared, &classify, &stat, interval, &tx);
                });
            if let Err(error) = thread {
                eprintln!("flea: could not start watch poller: {error}");
            }
        });
        Self { schedule, startup }
    }

    fn change(&self, update: impl FnOnce(&mut Watched) -> bool) {
        let (state, wake) = &*self.schedule;
        let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
        if update(&mut state) {
            state.changed = true;
            wake.notify_one();
        }
    }

    pub fn set(&self, path: PathBuf) {
        let _ = &*self.startup;
        self.change(|state| {
            if let Some(previous) = state.open.replace(Folder::new(path)) {
                previous.close();
            }
            true
        });
    }

    pub fn set_children(&self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut wanted: HashSet<_> = paths.into_iter().collect();
        if !wanted.is_empty() {
            let _ = &*self.startup;
        }
        self.change(|state| {
            let before = state.children.len();
            let mut recheck = false;
            state.children.retain(|path, folder| {
                if wanted.remove(path) {
                    recheck |= folder.local.swap(false, Ordering::Relaxed);
                    true
                } else {
                    folder.close();
                    false
                }
            });
            let changed = recheck || before != state.children.len() || !wanted.is_empty();
            state.children.extend(
                wanted
                    .into_iter()
                    .map(|path| (path.clone(), Folder::new(path))),
            );
            changed
        });
    }

    pub fn clear(&self) {
        self.change(|state| {
            state.clear();
            true
        });
    }
}

impl Drop for Poller {
    fn drop(&mut self) {
        self.change(|state| {
            state.clear();
            state.stopped = true;
            true
        });
    }
}

fn run(
    schedule: &Schedule,
    classify: &Classify,
    stat: &Stat,
    interval: Duration,
    tx: &Sender<Event>,
) {
    let (state, wake) = &**schedule;
    let wedged = Wedged::default();
    let mut state_guard = state.lock().unwrap_or_else(|p| p.into_inner());
    let mut active = false;
    let unchanged = |state: &mut Watched| !state.changed && !state.stopped;
    loop {
        state_guard = if active {
            wake.wait_timeout_while(state_guard, interval, unchanged)
                .unwrap_or_else(|p| p.into_inner())
                .0
        } else {
            wake.wait_while(state_guard, unchanged)
                .unwrap_or_else(|p| p.into_inner())
        };
        if state_guard.stopped {
            return;
        }
        state_guard.changed = false;
        let folders = state_guard.folders();
        drop(state_guard);
        active = poll_round(
            &folders,
            &wedged,
            classify,
            stat,
            Duration::from_secs(STAT_TIMEOUT_SECS),
            tx,
        );
        state_guard = state.lock().unwrap_or_else(|p| p.into_inner());
    }
}

#[cfg(test)]
#[path = "watchpoll_tests.rs"]
mod tests;
