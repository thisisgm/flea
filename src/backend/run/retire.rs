//! What a landed listing replaced, torn down after its rows are on the wire.
use crate::backend::dirsizewatch::Pins;
use crate::backend::listing::Listing;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

// A listing this long leaves megabytes of freed arena and sort keys behind, enough to pay for a trim.
pub(in crate::backend) const TRIM_ROWS: usize = 10_000;
// Fewer watches than this are removed in less time than a thread takes to start.
const INLINE_WATCHES: usize = 128;
// Past this many the caller drops its own listing, so quick navigation never piles old ones up in memory.
const WAITING_LIMIT: usize = 8;
// A trim walks the whole heap under its locks, so one runs only once this long passes without another ask.
const TRIM_QUIET: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) struct Retired {
    pins: Vec<Pins>,
    listing: Option<Listing>,
    trim: bool,
}

#[derive(Default)]
struct Queue {
    running: bool,
    waiting: Vec<Retired>,
    trim: bool,
    // Counts every ask, so the thread knows a quiet wait from a busy one.
    asked: u64,
    #[cfg(test)]
    threads: usize,
}

struct Retirer {
    queue: Mutex<Queue>,
    ask: Condvar,
    give_back: fn(),
}

static RETIRER: Retirer = Retirer::new(crate::heap::give_back);

impl Retired {
    pub(super) fn new(pins: Vec<Pins>, listing: Listing) -> Self {
        Self {
            trim: listing.len() >= TRIM_ROWS,
            pins,
            listing: Some(listing),
        }
    }

    // Closing an inotify descriptor waits for the kernel to retire its marks, so a guard is not closed on the loop.
    pub(super) fn heavy(&self) -> bool {
        self.trim
            || self.listing.as_ref().is_some_and(Listing::guarded)
            || self.pins.iter().map(Pins::watches).sum::<usize>() > INLINE_WATCHES
    }

    // The caller has flushed its answer.
    pub(super) fn tear_down(self) {
        if self.heavy() {
            RETIRER.take(self);
        }
    }
}

// Freed sort keys and match lists of a large listing go back to the OS without holding the loop.
pub(in crate::backend::run) fn trim_after(rows: usize) {
    if rows >= TRIM_ROWS {
        RETIRER.take(Retired {
            trim: true,
            ..Default::default()
        });
    }
}

impl Retirer {
    const fn new(give_back: fn()) -> Self {
        Self {
            queue: Mutex::new(Queue {
                running: false,
                waiting: Vec::new(),
                trim: false,
                asked: 0,
                #[cfg(test)]
                threads: 0,
            }),
            ask: Condvar::new(),
            give_back,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // One thread serves every ask that lands while it runs, so a typed query or a run of folders starts no other.
    fn take(&'static self, retired: Retired) {
        let mut queue = self.lock();
        queue.trim |= retired.trim;
        queue.asked += 1;
        let only_trim = retired.listing.is_none() && retired.pins.is_empty();
        let over = if only_trim || queue.waiting.len() >= WAITING_LIMIT {
            Some(retired)
        } else {
            queue.waiting.push(retired);
            None
        };
        let started = std::mem::replace(&mut queue.running, true);
        drop(queue);
        drop(over);
        if started {
            return self.ask.notify_one();
        }
        let thread = std::thread::Builder::new().name("flea-retire".into());
        if thread.spawn(|| self.serve()).is_err() {
            let mut queue = self.lock();
            let left = std::mem::take(&mut *queue);
            drop(queue);
            drop(left);
            (self.give_back)();
        }
    }

    fn serve(&self) {
        let _running = Running(self);
        let mut queue = self.lock();
        #[cfg(test)]
        {
            queue.threads += 1;
        }
        loop {
            if !queue.waiting.is_empty() {
                let batch = std::mem::take(&mut queue.waiting);
                drop(queue);
                drop(batch);
                queue = self.lock();
            } else if queue.trim {
                let asked = queue.asked;
                let waited = self
                    .ask
                    .wait_timeout_while(queue, TRIM_QUIET, |queue| queue.asked == asked);
                queue = waited.unwrap_or_else(PoisonError::into_inner).0;
                if queue.asked == asked {
                    queue.trim = false;
                    drop(queue);
                    (self.give_back)();
                    queue = self.lock();
                }
            } else {
                queue.running = false;
                return;
            }
        }
    }
}

// A thread that ends by a panic lets the next ask start another; a plain return already said so under the lock.
struct Running<'a>(&'a Retirer);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.lock().running = false;
        }
    }
}

#[cfg(test)]
#[path = "retire_tests.rs"]
mod tests;
