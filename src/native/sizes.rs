//! Recursive folder sizes: a bounded parallel walk, with a short-lived cache.
use super::platform::DirEntry;
use super::walk::{root, walk, Node, Visitor};
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const MAX_ENTRIES: usize = 400_000;
const MAX_TIME: Duration = Duration::from_millis(1500);
/// A change deep inside a folder is not announced, so no answer is trusted for longer than this.
const FRESH: Duration = Duration::from_secs(20);
const MAX_CACHED: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub bytes: u64,
    pub partial: bool,
}

#[derive(Default)]
pub struct Sizes {
    generation: AtomicU64,
    cache: Mutex<HashMap<PathBuf, (Instant, Size)>>,
}

const COUNT_BATCH: usize = 64;

struct Sum<'a> {
    bytes: u64,
    local_entries: usize,
    entries: &'a AtomicUsize,
}

impl Visitor<()> for Sum<'_> {
    fn entry(&mut self, _: &Node<()>, entry: &DirEntry<'_>) -> ControlFlow<(), Option<()>> {
        self.local_entries += 1;
        if self.local_entries >= COUNT_BATCH {
            let prev = self
                .entries
                .fetch_add(self.local_entries, Ordering::Relaxed);
            self.local_entries = 0;
            if prev >= MAX_ENTRIES {
                return ControlFlow::Break(());
            }
        }
        if !entry.kind.is_dir() {
            self.bytes = self.bytes.saturating_add(entry.size);
        }
        ControlFlow::Continue(Some(()))
    }
}

impl Drop for Sum<'_> {
    fn drop(&mut self) {
        if self.local_entries > 0 {
            self.entries
                .fetch_add(self.local_entries, Ordering::Relaxed);
        }
    }
}

impl Sizes {
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Drops every cached answer, after a write that may have changed one.
    pub fn forget(&self) {
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub fn cached(&self, dir: &Path) -> Option<Size> {
        let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache
            .get(dir)
            .filter(|(at, _)| at.elapsed() < FRESH)
            .map(|(_, size)| *size)
    }

    /// None when `generation` was cancelled before the walk finished.
    pub fn measure(&self, dir: &Path, generation: u64) -> Option<Size> {
        let started = Instant::now();
        let entries = AtomicUsize::new(0);
        let stale = || self.generation() != generation;
        let sums = walk(
            root(dir),
            &|| stale() || started.elapsed() >= MAX_TIME,
            || Sum {
                bytes: 0,
                local_entries: 0,
                entries: &entries,
            },
        );
        if stale() {
            return None;
        }
        let size = Size {
            bytes: sums
                .iter()
                .map(|sum| sum.bytes)
                .fold(0, u64::saturating_add),
            partial: entries.load(Ordering::Relaxed) > MAX_ENTRIES || started.elapsed() >= MAX_TIME,
        };
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.len() >= MAX_CACHED {
            cache.clear();
        }
        cache.insert(dir.to_path_buf(), (Instant::now(), size));
        Some(size)
    }
}
