use crate::backend::events::Event;
use crate::backend::events::Sender;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

#[path = "watchpoll_schedule.rs"]
mod schedule;
use schedule::{run, MountWatch, Schedule};

#[path = "watchpoll_path.rs"]
pub(super) mod path_watch;
use path_watch::PathWatch;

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
type Classify = Arc<dyn Fn(&Path, &mut Option<PathWatch>) -> Option<&'static str> + Send + Sync>;
type Probe = (Option<&'static str>, i64, Option<PathWatch>);
type Stat = Arc<dyn Fn(&Path) -> i64 + Send + Sync>;
type Wedged = Arc<Mutex<HashMap<PathBuf, (Instant, Arc<AtomicBool>)>>>;

// Sample input: stub class "network" with stub mtime 7 answers Some(("network", 7)), a stub blocked on a channel answers None past 50 ms.
fn classify_and_stat_under_deadline(
    path: &Path,
    classify: Classify,
    stat: Stat,
    timeout: Duration,
) -> (Option<Probe>, Arc<AtomicBool>) {
    let done = Arc::new(AtomicBool::new(false));
    let back = Arc::clone(&done);
    let (over, rx) = std::sync::mpsc::channel();
    let owned = path.to_path_buf();
    if std::thread::Builder::new()
        .name("flea-watchpoll-stat".into())
        .spawn(move || {
            let mut watch = None;
            let class = classify(&owned, &mut watch);
            // A class no poll wants costs no stat, so a local folder never waits on its own mtime.
            let mtime = if class.is_some_and(polls) {
                stat(&owned)
            } else {
                0
            };
            back.store(true, Ordering::Relaxed);
            let _ = over.send((class, mtime, watch));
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
) -> Option<Arc<PathWatch>> {
    {
        let mut wedged = wedged.lock().unwrap_or_else(|p| p.into_inner());
        // A helper still out keeps its mark past the TTL, so one dead path holds one thread.
        wedged.retain(|_, (t, done)| {
            t.elapsed() < Duration::from_secs(WEDGED_TTL_SECS) || !done.load(Ordering::Relaxed)
        });
        if wedged.contains_key(open) {
            return None;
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
        Some((None, _, _)) => {}
        Some((Some(class), mtime, watch)) => {
            if !polls(class) {
                return watch.map(Arc::new);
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
    None
}

#[derive(Default)]
struct Locality {
    generation: u64,
    watch: Option<Arc<PathWatch>>,
}

struct Folder {
    state: Mutex<(PathBuf, i64)>,
    locality: Mutex<Locality>,
}

impl Folder {
    fn new(path: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((path, 0)),
            locality: Mutex::new(Locality::default()),
        })
    }

    // Answers the watch it lets go of, so the caller chooses which thread waits for the kernel to close it.
    fn recheck(&self) -> Option<Arc<PathWatch>> {
        let mut locality = self.locality.lock().unwrap_or_else(|p| p.into_inner());
        locality.generation = locality.generation.wrapping_add(1);
        locality.watch.take()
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
    // Closing an inotify descriptor can wait a millisecond, so the poll thread closes these and never the loop.
    retired: Vec<Arc<PathWatch>>,
    changed: bool,
    stopped: bool,
    #[cfg(test)]
    settled: Option<std::sync::mpsc::Sender<()>>,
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
            self.retired.extend(folder.recheck());
        }
    }

    // Keeps the wanted folders, each to be classified again, and says whether a fresh round is due.
    fn set_children(&mut self, mut wanted: HashSet<PathBuf>) -> bool {
        let had_children = !self.children.is_empty();
        let retired = &mut self.retired;
        self.children.retain(|path, folder| {
            let kept = wanted.remove(path);
            if !kept {
                folder.close();
            }
            // Invalidate in-flight locality and wake the scheduler for a fresh round.
            retired.extend(folder.recheck());
            kept
        });
        let changed = had_children || !wanted.is_empty();
        self.children.extend(
            wanted
                .into_iter()
                .map(|path| (path.clone(), Folder::new(path))),
        );
        changed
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
        let generation = {
            let locality = folder.locality.lock().unwrap_or_else(|p| p.into_inner());
            if locality.watch.is_some() {
                continue;
            }
            locality.generation
        };
        let path = folder
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .0
            .clone();
        if !path.as_os_str().is_empty() {
            let watch = poll_once(&path, &folder.state, wedged, classify, stat, timeout, tx);
            let mut locality = folder.locality.lock().unwrap_or_else(|p| p.into_inner());
            // A probe started before Folder::recheck cannot park the folder.
            if locality.generation == generation {
                active |= watch.is_none();
                locality.watch = watch;
            }
        }
    }
    active
}

pub struct Poller {
    startup: super::lazy::Lazy<Arc<Schedule>>,
}

impl Poller {
    pub fn new(tx: Sender<Event>) -> Self {
        Self::with_interval(
            tx,
            Arc::new(super::extclass::watch_class),
            Arc::new(stat_mtime),
            Duration::from_secs(POLL_SECS),
        )
    }

    pub(super) fn with_interval(
        tx: Sender<Event>,
        classify: Classify,
        stat: Stat,
        interval: Duration,
    ) -> Self {
        Self::with_mounts(tx, classify, stat, interval, MountWatch::default)
    }

    fn with_mounts(
        tx: Sender<Event>,
        classify: Classify,
        stat: Stat,
        interval: Duration,
        mounts: impl FnOnce() -> MountWatch + Send + 'static,
    ) -> Self {
        let startup = super::lazy::Lazy::new(move || {
            let schedule = Arc::new(Schedule::new());
            let shared = Arc::clone(&schedule);
            let thread = std::thread::Builder::new()
                .name("flea-watchpoll".into())
                .spawn(move || run(&shared, &classify, &stat, interval, &tx, mounts()));
            if let Err(error) = thread {
                eprintln!("flea: could not start watch poller: {error}");
            }
            schedule
        });
        Self { startup }
    }

    pub fn set(&self, path: PathBuf) {
        self.startup.change(|state| {
            if let Some(previous) = state.open.replace(Folder::new(path)) {
                previous.close();
                state.retired.extend(previous.recheck());
            }
            true
        });
    }

    // The open folder already reported a kernel change. Rebase its fallback poll off-loop.
    pub(super) fn rebase(&self, path: &Path) {
        if let Some(schedule) = self.startup.get() {
            schedule.change(|state| {
                let Some(folder) = state.open.as_ref() else { return false };
                let mut held = folder.state.lock().unwrap_or_else(|p| p.into_inner());
                if held.0 != path || held.1 == 0 {
                    return false;
                }
                // Retire any in-flight probe along with the old baseline.
                held.0.clear();
                drop(held);
                let previous = state.open.replace(Folder::new(path.to_path_buf())).unwrap();
                state.retired.extend(previous.recheck());
                true
            });
        }
    }

    pub fn set_children(&self, paths: impl IntoIterator<Item = PathBuf>) {
        let wanted: HashSet<_> = paths.into_iter().collect();
        let schedule = if wanted.is_empty() {
            let Some(schedule) = self.startup.get() else {
                return;
            };
            schedule
        } else {
            &*self.startup
        };
        schedule.change(|state| state.set_children(wanted));
    }

    #[cfg(test)]
    pub(super) fn test_finish_round(&self) {
        let (send, done) = std::sync::mpsc::channel();
        self.startup.change(|state| {
            state.settled = Some(send);
            true
        });
        done.recv_timeout(Duration::from_secs(STAT_TIMEOUT_SECS))
            .expect("post-update round finished");
    }

    pub fn clear(&self) {
        if let Some(schedule) = self.startup.get() {
            schedule.change(|state| {
                state.clear();
                true
            });
        }
    }
}

impl Drop for Poller {
    fn drop(&mut self) {
        if let Some(schedule) = self.startup.get() {
            schedule.change(|state| {
                state.clear();
                state.stopped = true;
                true
            });
        }
    }
}

#[cfg(test)]
#[path = "watchpoll_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "watchpoll_live_tests.rs"]
mod live_tests;
