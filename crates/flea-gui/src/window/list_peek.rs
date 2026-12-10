//! Reads folder entries off the UI thread, with a deadline for the displayed answer.
//! A newer request cancels the previous read between entries. A blocked syscall keeps its worker
//! slot until it returns, and its answer is discarded after the deadline.
use crate::state::Shell;
use gpui::Context;
use std::{
    cell::RefCell,
    sync::atomic::{AtomicU64, Ordering},
};

mod scan;

/// A folder preview older than this is read again, so a folder that changed under it catches up.
const PEEK_FRESH: std::time::Duration = std::time::Duration::from_secs(2);

/// A read past this deadline reports a timeout, allowing a different folder to use a free slot.
const STALL: std::time::Duration = std::time::Duration::from_secs(3);

/// One active read and room for one replacement when a filesystem call stalls.
const MAX_WORKERS: usize = 2;

/// What the preview can display for the requested folder.
#[derive(Clone)]
pub(super) enum Answer {
    Listed(Vec<(String, bool)>, usize),
    Failed(String),
    Held,
    TimedOut,
    Busy,
}

struct Peek {
    path: String,
    hidden: bool,
    released: bool,
    loads: [bool; 4],
    /// The read this peek waits for; only that read's answer lands here.
    generation: u64,
    read_at: std::time::Instant,
    entries: Option<Answer>,
}

#[derive(Default)]
struct Peeks {
    shown: Option<Peek>,
    workers: Vec<Worker>,
    next: u64,
    /// The folder Load released under Load: manual or a held storage class, with the listing it was released
    /// in, until the cursor leaves it, the listing changes or the preview stops drawing it.
    released: Option<(String, usize)>,
}

struct Worker {
    generation: u64,
    timed_out: bool,
}

impl Peeks {
    fn timeout(&mut self, generation: u64) -> bool {
        let Some(worker) = self
            .workers
            .iter_mut()
            .find(|worker| worker.generation == generation)
        else {
            return false;
        };
        worker.timed_out = true;
        if let Some(shown) = self
            .shown
            .as_mut()
            .filter(|shown| shown.generation == generation)
        {
            shown.entries = Some(Answer::TimedOut);
            WANTED.store(0, Ordering::Relaxed);
        }
        true
    }

    fn finish(&mut self, generation: u64, read: Option<Answer>) {
        let Some(index) = self
            .workers
            .iter()
            .position(|worker| worker.generation == generation)
        else {
            return;
        };
        if !self.workers.swap_remove(index).timed_out {
            if let Some(shown) = self
                .shown
                .as_mut()
                .filter(|shown| shown.generation == generation)
            {
                shown.entries = read;
                shown.read_at = std::time::Instant::now();
            }
        }
    }

    fn can_start(&self) -> bool {
        self.workers.len() < MAX_WORKERS && !self.reading()
    }

    fn reading(&self) -> bool {
        self.workers.iter().any(|worker| !worker.timed_out)
    }
}

thread_local! {
    static PEEK: RefCell<Peeks> = RefCell::default();
}

/// The generation a running read checks between entries: once a newer folder is wanted it stops early.
static WANTED: AtomicU64 = AtomicU64::new(0);

/// Load (Ctrl+Space) on a folder row beside the list: its entries are read even where the preview waits to be
/// asked. False when the cursor row is no single folder.
pub(crate) fn release(host: &super::pane::PaneHost) -> bool {
    let Some(row) = host
        .pane
        .held
        .row(host.pane.cursor)
        .filter(|row| row.dir && !row.name.is_empty() && host.selected.len() <= 1)
    else {
        return false;
    };
    let path = join(host.pane.path(), &row.name);
    PEEK.with(|peek| peek.borrow_mut().released = Some((path, host.pane.held.listing)));
    true
}

/// Whether the answer of read `generation` is still the one the preview shows.
fn still_shown(generation: u64) -> bool {
    PEEK.with(|peek| {
        peek.borrow().shown.as_ref().is_some_and(|shown| {
            shown.generation == generation
                && shown.entries.is_some()
                && !matches!(shown.entries, Some(Answer::TimedOut))
        })
    })
}

pub(super) fn join(directory: &str, name: &str) -> String {
    if name.starts_with('/') {
        name.to_owned()
    } else if directory.ends_with('/') {
        format!("{directory}{name}")
    } else {
        format!("{directory}/{name}")
    }
}

/// What the preview lists for this folder, once a read for it has answered.
pub(super) fn shown(path: &str, hidden: bool, released: bool) -> Option<Answer> {
    PEEK.with(|peek| {
        let peek = peek.borrow();
        let shown = peek.shown.as_ref().filter(|shown| {
            shown.path == path && shown.hidden == hidden && shown.released == released
        })?;
        shown.entries.clone().or_else(|| {
            (peek.workers.len() == MAX_WORKERS && !peek.reading()).then_some(Answer::Busy)
        })
    })
}

/// Whether Load released this folder in this listing, forgetting a release for anything else.
pub(super) fn released(path: &str, listing: usize) -> bool {
    PEEK.with(|peek| {
        let mut peek = peek.borrow_mut();
        peek.released = peek
            .released
            .take()
            .filter(|(released, at)| released == path && *at == listing);
        peek.released.is_some()
    })
}

/// The preview draws no folder this frame (a file row, a folder it may not read, the preview hidden or another
/// view): forget its release and cancel the read at its next entry.
pub(super) fn leave() {
    PEEK.with(|peek| {
        let mut peek = peek.borrow_mut();
        if peek.shown.is_none() && peek.released.is_none() {
            return;
        }
        peek.shown = None;
        peek.released = None;
        peek.next += 1;
        WANTED.store(peek.next, Ordering::Relaxed);
    })
}

impl Shell {
    /// Refresh stale answers and keep a timed-out answer visible until the selection or its rules change.
    pub(super) fn peek(
        &self,
        path: &str,
        hidden: bool,
        released: bool,
        loads: [bool; 4],
        cx: &mut Context<Self>,
    ) {
        let start = PEEK.with(|peek| {
            let mut peek = peek.borrow_mut();
            let current = peek.shown.as_ref().is_some_and(|shown| {
                shown.path == path
                    && shown.hidden == hidden
                    && shown.released == released
                    && shown.loads == loads
            });
            let fresh = current
                && peek.shown.as_ref().is_some_and(|shown| {
                    shown.entries.is_none()
                        || matches!(shown.entries, Some(Answer::TimedOut))
                        || shown.read_at.elapsed() < PEEK_FRESH
                });
            if !current {
                // A read for another folder stops early; the peek waits for its own read.
                peek.next += 1;
                let generation = peek.next;
                WANTED.store(generation, Ordering::Relaxed);
                peek.shown = Some(Peek {
                    path: path.to_owned(),
                    hidden,
                    released,
                    loads,
                    generation,
                    read_at: std::time::Instant::now(),
                    entries: None,
                });
            } else if !fresh && peek.can_start() {
                // A re-read of the folder already shown keeps its entries until the new ones land.
                peek.next += 1;
                let generation = peek.next;
                WANTED.store(generation, Ordering::Relaxed);
                if let Some(shown) = peek.shown.as_mut() {
                    shown.generation = generation;
                    shown.read_at = std::time::Instant::now();
                }
            }
            let shown = peek.shown.as_ref()?;
            let waiting = shown.entries.is_none() || !fresh;
            (waiting && peek.can_start()).then_some(shown.generation)
        });
        let Some(generation) = start else { return };
        PEEK.with(|peek| {
            peek.borrow_mut().workers.push(Worker {
                generation,
                timed_out: false,
            })
        });
        let wanted = path.to_owned();
        // Its own thread, so a read stuck in the filesystem never holds a shared executor thread.
        let (sender, answer) = async_channel::bounded(1);
        let spawned = std::thread::Builder::new()
            .name("flea-list-peek".into())
            .spawn(move || {
                let _ =
                    sender.send_blocking(scan::read(&wanted, hidden, generation, released, loads));
            });
        if let Err(error) = spawned {
            PEEK.with(|peek| {
                peek.borrow_mut()
                    .finish(generation, Some(Answer::Failed(error.to_string())))
            });
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STALL).await;
            if PEEK.with(|peek| peek.borrow_mut().timeout(generation)) {
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let read = answer
                .recv()
                .await
                .unwrap_or_else(|_| Some(Answer::Failed("Folder preview worker stopped".into())));
            PEEK.with(|peek| peek.borrow_mut().finish(generation, read));
            // Drawn again, the folder now under the cursor starts its own read if it still waits.
            let _ = this.update(cx, |_, cx| cx.notify());
            // While this answer stays shown, an idle window still wakes once it goes stale, so entries
            // deleted or added meanwhile show; a newer read or another folder ends the wait.
            cx.background_executor().timer(PEEK_FRESH).await;
            if still_shown(generation) {
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "list_peek_tests.rs"]
mod tests;
