// A folder already listed by size keeps every size its re-list walks for as long as that tree stays watched and unchanged,
// so the next re-list walks only what changed, whether or not a row is drawn.
use super::{walk_display_with, CachedSize, DirSize, Stop};
use crate::backend::dirsizewatch::{walk_pinned, Pins, Settled, TreeWatch};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

// The sizes an order starts from, and what collects its walks when they are to be kept.
#[derive(Default)]
pub struct Known {
    sizes: HashMap<PathBuf, CachedSize>,
    pub pass: Option<Pass>,
}

impl Known {
    pub fn new() -> Known {
        Known::default()
    }
}

impl std::ops::Deref for Known {
    type Target = HashMap<PathBuf, CachedSize>;
    fn deref(&self) -> &Self::Target {
        &self.sizes
    }
}

impl std::ops::DerefMut for Known {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.sizes
    }
}

impl FromIterator<(PathBuf, CachedSize)> for Known {
    fn from_iter<T: IntoIterator<Item = (PathBuf, CachedSize)>>(sizes: T) -> Known {
        Known {
            sizes: sizes.into_iter().collect(),
            pass: None,
        }
    }
}

#[cfg(test)]
impl<const N: usize> From<[(PathBuf, CachedSize); N]> for Known {
    fn from(sizes: [(PathBuf, CachedSize); N]) -> Known {
        sizes.into_iter().collect()
    }
}

// A tree that keeps changing, or cannot be watched, is still walked every time but armed for at most one part in fifty of it.
const FACTOR: u32 = 50;
const LONGEST: Duration = Duration::from_secs(60);
// A walk shorter than this costs too little to remember.
const COSTLY: Duration = Duration::from_millis(1);

struct Walked {
    path: PathBuf,
    bytes: u64,
    took: Duration,
    pins: Option<Pins>,
}

// One re-list's walks, collected from its workers for the loop to keep.
pub struct Pass {
    watch: TreeWatch,
    unarmed: HashMap<PathBuf, Instant>,
    walked: Mutex<Vec<Walked>>,
}

impl Pass {
    pub fn walk(&self, path: &Path, stop: &(dyn Fn() -> bool + Sync), mounts: &str) -> DirSize {
        if self.unarmed.contains_key(path) {
            return walk_display_with(path, Stop::Local(stop), mounts, None, None).0;
        }
        let started = Instant::now();
        let (size, pins) = walk_pinned(path, Stop::Shared(stop), &self.watch, mounts);
        // Pins that will not be kept go back now, so the folders after this one can use the room.
        let pins = Some(pins).filter(|pins| !size.partial && pins.fresh());
        let walked = Walked {
            path: path.to_path_buf(),
            bytes: size.bytes,
            took: started.elapsed(),
            pins,
        };
        self.walked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(walked);
        size
    }
}

// When each costly tree may next be armed; its walks never wait for it.
#[derive(Default)]
pub struct Arming(HashMap<PathBuf, Instant>);

impl Arming {
    pub fn begin(&mut self, watch: &TreeWatch) -> Pass {
        let now = Instant::now();
        self.0.retain(|_, next| *next > now);
        Pass {
            watch: watch.clone(),
            unarmed: self.0.clone(),
            walked: Mutex::default(),
        }
    }

    // Called once the answer is out, because letting go of a large tree's watches takes a while.
    pub fn land(&mut self, known: &Known, settled: &mut Settled) {
        let Some(pass) = &known.pass else { return };
        let mut walked = pass.walked.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        for walked in std::mem::take(&mut *walked) {
            if walked.took >= COSTLY {
                let next = now + walked.took.saturating_mul(FACTOR).min(LONGEST);
                self.0.insert(walked.path.clone(), next);
            }
            if let Some(pins) = walked.pins {
                settled.settle(walked.path, walked.bytes, pins);
            }
        }
    }
}

#[cfg(test)]
#[path = "dirsizepass_tests.rs"]
mod tests;
