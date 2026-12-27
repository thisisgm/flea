// The directories the columns view peeks at, watched so a neighbour column follows an outside change; see docs/protocol.md "changed".
use crate::backend::events::Event;
use crate::backend::events::Sender;
use crate::backend::peekpump::{pump, Pump};
use std::collections::VecDeque;
use std::ffi::c_int;
use std::path::{Path, PathBuf};

// Parent, grandparent, great-grandparent and the child column, plus room for one navigation's leftovers.
const PEEK_WATCH_CAP: usize = 8;

unsafe extern "C" {
    fn inotify_rm_watch(fd: c_int, wd: c_int) -> c_int;
}

// Its own inotify descriptor, so a descriptor removed here can never be the listed directory's own watch.
pub struct PeekWatch {
    pump: super::lazy::Lazy<std::sync::Arc<Pump>>,
    pub(super) scans: Option<super::run::mailbox::Worker<super::peek::worker::Job>>,
    held: VecDeque<(c_int, PathBuf, bool)>,
    // The column directories the client draws now, once it has said; None until its first keep.
    shown: Option<Vec<PathBuf>>,
}

impl PeekWatch {
    // A box with no inotify keeps its neighbour columns as live as before.
    pub fn start(tx: Sender<Event>) -> PeekWatch {
        PeekWatch {
            pump: super::lazy::Lazy::new(move || {
                std::sync::Arc::new(Pump::start(move |fd, stop| pump(fd, tx, stop)))
            }),
            scans: None,
            held: VecDeque::new(),
            shown: None,
        }
    }

    #[cfg(test)]
    pub fn raw_fd(&self) -> c_int {
        self.pump.fd
    }

    // The peek worker leases the descriptor so it can arm the watch off the backend loop.
    pub(super) fn lease(&self) -> std::sync::Arc<Pump> {
        std::sync::Arc::clone(&self.pump)
    }

    // Only a directory the client still draws stays watched, so a column on screen never loses its watch to one scrolled past.
    pub fn keep(&mut self, shown: Vec<PathBuf>) {
        let fd = self.pump.get().map_or(-1, |pump| pump.fd);
        self.held.retain(|(wd, path, _)| {
            let drawn = shown.contains(path);
            if !drawn {
                unsafe { inotify_rm_watch(fd, *wd) };
            }
            drawn
        });
        self.shown = Some(shown);
    }

    // A path armed twice answers the descriptor it already had, so it is held once; the oldest goes past the cap, a guard behind keep.
    pub fn register(&mut self, wd: c_int, path: PathBuf, hidden: bool) {
        if wd < 0 {
            return;
        }
        // A peek answered after the client scrolled on arms a column nobody draws any more.
        if self
            .shown
            .as_ref()
            .is_some_and(|shown| !shown.contains(&path))
        {
            unsafe { inotify_rm_watch(self.pump.fd, wd) };
            return;
        }
        // A path can acquire a new descriptor when the directory at that name is replaced.
        self.held.retain(|(old, held, _)| {
            if *old == wd || *held != path {
                return true;
            }
            // SAFETY: pump owns the open inotify fd and old was registered on it.
            unsafe { inotify_rm_watch(self.pump.fd, *old) };
            false
        });
        if let Some((_, held, mode)) = self.held.iter_mut().find(|(held, _, _)| *held == wd) {
            *held = path;
            *mode = hidden;
            return;
        }
        self.held.push_back((wd, path, hidden));
        while self.held.len() > PEEK_WATCH_CAP {
            if let Some((old, _, _)) = self.held.pop_front() {
                unsafe { inotify_rm_watch(self.pump.fd, old) };
            }
        }
    }

    // The kernel dropped this watch itself, a deleted or unmounted directory, so it stops counting toward the cap.
    pub fn forget(&mut self, wd: c_int) {
        self.held.retain(|(held, _, _)| *held != wd);
    }

    pub(super) fn shows_hidden(&self, wd: c_int) -> bool {
        self.held.iter().any(|(held, _, hidden)| *held == wd && *hidden)
    }

    pub(super) fn paths(&self) -> impl Iterator<Item = (i32, &Path, bool)> {
        self.held.iter().map(|(wd, path, hidden)| (*wd, path.as_path(), *hidden))
    }

    // A removed watch's own late IN_IGNORED names a descriptor nobody holds, so it answers nothing.
    pub fn path_of(&self, wd: c_int) -> Option<&Path> {
        self.held
            .iter()
            .find(|(held, _, _)| *held == wd)
            .map(|(_, path, _)| path.as_path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::events::channel;
    use crate::backend::testdir::TestDir;
    use crate::backend::watch::Watch;
    use std::time::Duration;

    // Bounds the wait for a kernel event; the test asserts what arrived, never how long it took.
    const EVENT_WAIT: Duration = Duration::from_secs(10);

    #[test]
    fn an_outside_create_in_a_peeked_directory_names_that_directory() {
        let d = TestDir::new("peekwatchcreate");
        let peeked = d.dir("peeked");
        let (tx, rx) = channel();
        let mut watch = PeekWatch::start(tx);
        let wd = Watch::add_raw(watch.raw_fd(), &peeked);
        assert!(wd >= 0, "a local directory can be watched");
        watch.register(wd, peeked.clone(), false);
        std::fs::write(peeked.join("new.txt"), "x").unwrap();
        let Event::PeekChanged(seen) = rx
            .recv_timeout(EVENT_WAIT)
            .expect("a create answers an event")
        else {
            panic!("not a peek event")
        };
        assert_eq!(watch.path_of(seen), Some(peeked.as_path()));
    }

    #[test]
    fn the_same_directory_armed_twice_is_held_once() {
        let d = TestDir::new("peekwatchtwice");
        let peeked = d.dir("peeked");
        let (tx, _rx) = channel();
        let mut watch = PeekWatch::start(tx);
        let (first, second) = (
            Watch::add_raw(watch.raw_fd(), &peeked),
            Watch::add_raw(watch.raw_fd(), &peeked),
        );
        assert_eq!(
            first, second,
            "inotify answers the descriptor it already holds"
        );
        watch.register(first, peeked.clone(), false);
        watch.register(second, peeked.clone(), false);
        assert_eq!(watch.held.len(), 1);
    }

    #[test]
    fn the_oldest_directory_is_unwatched_past_the_cap() {
        let d = TestDir::new("peekwatchcap");
        let (tx, _rx) = channel();
        let mut watch = PeekWatch::start(tx);
        let mut armed = Vec::new();
        for n in 0..=PEEK_WATCH_CAP {
            let dir = d.dir(&format!("d{n}"));
            let wd = Watch::add_raw(watch.raw_fd(), &dir);
            watch.register(wd, dir.clone(), false);
            armed.push((wd, dir));
        }
        assert_eq!(watch.held.len(), PEEK_WATCH_CAP);
        assert_eq!(
            watch.path_of(armed[0].0),
            None,
            "the oldest watch was dropped"
        );
        assert_eq!(
            watch.path_of(armed[PEEK_WATCH_CAP].0),
            Some(armed[PEEK_WATCH_CAP].1.as_path())
        );
    }

    #[test]
    fn no_descriptor_is_held() {
        let (tx, _rx) = channel();
        let mut watch = PeekWatch::start(tx);
        watch.register(-1, PathBuf::from("/nowhere"), false);
        assert_eq!(watch.held.len(), 0);
    }

    // Sample input: three columns slide over eleven directories; a column already answered is never re-peeked, so never re-armed.
    #[test]
    fn a_column_still_shown_keeps_its_watch_while_the_others_scroll_past() {
        let d = TestDir::new("peekwatchscroll");
        let (tx, rx) = channel();
        let mut watch = PeekWatch::start(tx);
        let dirs: Vec<PathBuf> = (0..=PEEK_WATCH_CAP + 2)
            .map(|n| d.dir(&format!("d{n}")))
            .collect();
        let anchor = dirs[0].clone();
        let (mut anchor_wd, mut asked) = (-1, Vec::new());
        for slide in 1..dirs.len() {
            let shown = vec![anchor.clone(), dirs[slide - 1].clone(), dirs[slide].clone()];
            watch.keep(shown.clone());
            for dir in shown.iter() {
                if asked.contains(dir) {
                    continue;
                }
                let wd = Watch::add_raw(watch.raw_fd(), dir);
                watch.register(wd, dir.clone(), false);
                asked.push(dir.clone());
                if *dir == anchor {
                    anchor_wd = wd;
                }
            }
        }
        assert_eq!(
            watch.path_of(anchor_wd),
            Some(anchor.as_path()),
            "a column on screen keeps its watch"
        );
        assert_eq!(watch.held.len(), 3, "only the columns drawn are held");
        std::fs::write(anchor.join("new.txt"), "x").unwrap();
        // The unwatched columns' own IN_IGNORED arrive first and name descriptors nobody holds.
        let named = loop {
            let Event::PeekChanged(seen) = rx
                .recv_timeout(EVENT_WAIT)
                .expect("a create in the still shown column answers an event")
            else {
                continue;
            };
            if let Some(path) = watch.path_of(seen) {
                break path.to_path_buf();
            }
        };
        assert_eq!(named, anchor);
    }

    // A peek whose reply lands after the client scrolled on arms a directory nobody draws any more.
    #[test]
    fn a_late_arm_of_a_column_no_longer_shown_is_unwatched_at_once() {
        let d = TestDir::new("peekwatchlate");
        let (tx, _rx) = channel();
        let mut watch = PeekWatch::start(tx);
        let (shown, gone) = (d.dir("shown"), d.dir("gone"));
        watch.keep(vec![shown.clone()]);
        let wd = Watch::add_raw(watch.raw_fd(), &gone);
        watch.register(wd, gone, false);
        assert_eq!(watch.held.len(), 0);
        assert_eq!(watch.path_of(wd), None);
    }

    #[test]
    fn a_deleted_peeked_directory_leaves_the_held_set() {
        let d = TestDir::new("peekwatchdeleted");
        let peeked = d.dir("peeked");
        let (tx, rx) = channel();
        let mut watch = PeekWatch::start(tx);
        let wd = Watch::add_raw(watch.raw_fd(), &peeked);
        watch.register(wd, peeked.clone(), false);
        std::fs::remove_dir(&peeked).unwrap();
        let mut changed_first = false;
        loop {
            match rx
                .recv_timeout(EVENT_WAIT)
                .expect("the kernel dropping a watch answers an event")
            {
                Event::PeekChanged(seen) if seen == wd => changed_first = true,
                Event::PeekGone(gone) => {
                    assert_eq!(gone, wd);
                    watch.forget(gone);
                    break;
                }
                _ => {}
            }
        }
        assert!(
            changed_first,
            "the column is told before its watch is forgotten"
        );
        assert_eq!(
            watch.held.len(),
            0,
            "a watch the kernel dropped is not held"
        );
    }

    // The pump thread owns the only other sender, so a disconnected channel is the thread having ended.
    #[test]
    fn dropping_the_watch_ends_its_pump_thread() {
        let (tx, rx) = channel();
        drop(PeekWatch::start(tx));
        assert!(
            matches!(
                rx.recv_timeout(EVENT_WAIT),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
            ),
            "the thread still holds its sender"
        );
    }
}
