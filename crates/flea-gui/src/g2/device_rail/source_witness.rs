//! Whether the launch's own lsblk still describes the drives, so the rail does not list them again.
use super::{seed::Seed, Source};
use crate::g2::device_rail::process::Outcome;
use std::path::{Path, PathBuf};

/// Bounds a mount table read on the window's thread; a longer one is listed again instead.
const TABLE_LIMIT: u64 = 1 << 20;
const COUNT_LIMIT: u64 = 64;

/// The kernel's event counter, this process's mounts and the file udev keeps while it still has events to handle.
struct Places {
    events: PathBuf,
    mounts: PathBuf,
    queue: PathBuf,
}

/// Taken before lsblk starts, so any drive or mount that changes after it is seen.
pub struct Witness {
    places: Places,
    seen: (String, String),
}

impl Witness {
    pub(super) fn take() -> Option<Self> {
        Self::at(Places {
            events: "/sys/kernel/uevent_seqnum".into(),
            mounts: "/proc/self/mountinfo".into(),
            queue: "/run/udev/queue".into(),
        })
    }

    fn at(places: Places) -> Option<Self> {
        let seen = places.read()?;
        Some(Self { places, seen })
    }

    pub(super) fn holds(&self) -> bool {
        self.places.read().as_ref() == Some(&self.seen)
    }
}

impl Places {
    // None while udev is busy, because lsblk reads the names udev writes.
    fn read(&self) -> Option<(String, String)> {
        if !matches!(self.queue.try_exists(), Ok(false)) {
            return None;
        }
        Some((
            text(&self.events, COUNT_LIMIT)?,
            text(&self.mounts, TABLE_LIMIT)?,
        ))
    }
}

fn text(path: &Path, limit: u64) -> Option<String> {
    use std::io::Read;
    let mut out = String::new();
    let file = std::fs::File::open(path).ok()?;
    let read = file.take(limit).read_to_string(&mut out).ok()? as u64;
    (read > 0 && read < limit).then_some(out)
}

impl Source {
    /// The launch's own lsblk answer, so DEVICES draws in the window's first frame (SW-07); with a witness it also stands in for the first poll.
    pub fn seed(&mut self, seed: Seed) {
        let _ = self.devices.list_exited(&Outcome {
            stdout: seed.listing,
            ..Outcome::default()
        });
        if seed.witness.is_some() {
            self.devices.answered_at_launch();
        }
        self.witness = seed.witness;
    }

    /// Asked once, when the watch is armed: from then on every change arrives as a wake.
    pub(super) fn launch_answer_holds(&mut self) -> bool {
        self.witness.take().is_some_and(|witness| witness.holds())
    }
}

#[cfg(test)]
#[path = "source_witness_tests.rs"]
pub(crate) mod tests;
