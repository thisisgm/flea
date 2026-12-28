//! A parallel tree walk shared by folder sizes, search, copy and delete. It runs on the calling thread
//! and only calls for help once a tree proves wide, so a small folder never pays for a thread.
use super::platform::{DirEntry, EntryKind, Os, Platform};
use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};

const MAX_WALKERS: usize = 8;
/// Directories waiting before helpers start.
const WIDE: usize = 4;

pub fn walkers() -> usize {
    std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(1, MAX_WALKERS)
}

/// A directory to read, with what the caller carries down to its children.
pub struct Node<T> {
    pub path: PathBuf,
    pub carry: T,
}

pub trait Visitor<T>: Send {
    /// Answers what a child directory carries; None leaves it unread. Links are never descended.
    fn entry(&mut self, parent: &Node<T>, entry: &DirEntry<'_>) -> ControlFlow<(), Option<T>>;
    /// A directory that could not be read.
    fn unread(&mut self, _node: &Node<T>, _error: io::Error) {}
}

struct Shared<T> {
    state: Mutex<(Vec<Node<T>>, usize)>,
    wake: Condvar,
    stopped: AtomicBool,
}

impl<T: Send> Shared<T> {
    /// The next directory, or None once every walker is idle with nothing left.
    fn next(&self) -> Option<Node<T>> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if self.stopped.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(node) = state.0.pop() {
                state.1 += 1;
                return Some(node);
            }
            if state.1 == 0 {
                return None;
            }
            state = self
                .wake
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Hands back the children of a finished directory; answers how many now wait.
    fn done(&self, children: &mut Vec<Node<T>>) -> usize {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.0.append(children);
        state.1 -= 1;
        let waiting = state.0.len();
        drop(state);
        self.wake.notify_all();
        waiting
    }

    fn stop(&self) {
        // Under the lock, so a walker between its check and its wait cannot miss this.
        let _state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.stopped.store(true, Ordering::Relaxed);
        self.wake.notify_all();
    }

    fn run<V: Visitor<T>>(
        &self,
        visitor: &mut V,
        cancelled: &dyn Fn() -> bool,
        wide: &mut dyn FnMut(),
    ) {
        let mut buffer = <Os as Platform>::Buffer::default();
        let mut children = Vec::new();
        while let Some(node) = self.next() {
            let mut stop = cancelled();
            if !stop {
                let read = Os::read_dir(&node.path, &mut buffer, |entry| {
                    match visitor.entry(&node, &entry) {
                        ControlFlow::Break(()) => stop = true,
                        ControlFlow::Continue(Some(carry)) if entry.kind == EntryKind::Dir => {
                            children.push(Node {
                                path: node.path.join(entry.name),
                                carry,
                            });
                        }
                        ControlFlow::Continue(_) => {}
                    }
                    !stop
                });
                if let Err(error) = read {
                    visitor.unread(&node, error);
                }
            }
            if stop {
                self.stop();
            }
            if self.done(&mut children) >= WIDE {
                wide();
            }
        }
    }
}

/// Reads every directory under `roots`, each exactly once, and answers one visitor per walker that ran.
pub fn walk<T: Send, V: Visitor<T>>(
    roots: Vec<Node<T>>,
    cancelled: &(dyn Fn() -> bool + Sync),
    visitor: impl Fn() -> V + Sync,
) -> Vec<V> {
    let shared = Shared {
        state: Mutex::new((roots, 0)),
        wake: Condvar::new(),
        stopped: AtomicBool::new(false),
    };
    let (shared, visitor) = (&shared, &visitor);
    std::thread::scope(|scope| {
        let mut helpers = Vec::new();
        let mut first = visitor();
        shared.run(&mut first, cancelled, &mut || {
            if helpers.is_empty() {
                helpers.extend((1..walkers()).map(|_| {
                    scope.spawn(move || {
                        let mut mine = visitor();
                        shared.run(&mut mine, cancelled, &mut || {});
                        mine
                    })
                }));
            }
        });
        let mut all = vec![first];
        all.extend(helpers.into_iter().filter_map(|helper| helper.join().ok()));
        all
    })
}

/// Runs `job` over every item on a small pool, or inline when there are too few to share.
pub fn each<I: Sync, S>(
    items: &[I],
    start: impl Fn() -> S + Sync,
    job: impl Fn(&mut S, &I) + Sync,
) {
    let threads = (std::thread::available_parallelism().map_or(4, |n| n.get()) * 2).clamp(2, 16);
    // Claim work in small chunks on large lists to cut atomic contention across 16 workers.
    let chunk = if items.len() >= 64 { 8 } else { 1 };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut state = start();
        loop {
            let from = next.fetch_add(chunk, Ordering::Relaxed);
            if from >= items.len() {
                break;
            }
            let to = (from + chunk).min(items.len());
            for item in &items[from..to] {
                job(&mut state, item);
            }
        }
    };
    if items.len() < 4 {
        return work();
    }
    std::thread::scope(|scope| {
        for _ in 1..threads.min(items.len()) {
            scope.spawn(work);
        }
        work();
    });
}

pub fn root(path: &Path) -> Vec<Node<()>> {
    vec![Node {
        path: path.to_path_buf(),
        carry: (),
    }]
}
