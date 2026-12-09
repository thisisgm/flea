use super::{Answer, WANTED};
use crate::window::list_mount::Mounts;
use std::{collections::BinaryHeap, fs, sync::atomic::Ordering};

/// Entries a folder preview lists at most; the count above them is the real one.
pub(super) const MAX_ENTRIES: usize = 500;

/// Symlinks a read follows to tell a folder from a file; past this many a link ranks as a file.
const MAX_FOLLOWED: usize = MAX_ENTRIES;

/// An entry in the order the preview lists them, folders first, then by name without case.
#[derive(PartialEq, Eq)]
struct Ranked {
    key: (bool, String),
    entry: (String, bool),
}

impl Ord for Ranked {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other
            .key
            .0
            .cmp(&self.key.0)
            .then_with(|| self.key.1.cmp(&other.key.1))
            .then_with(|| self.entry.0.cmp(&other.entry.0))
    }
}

impl PartialOrd for Ranked {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// The first MAX_ENTRIES entries in listing order and the whole count, holding no more than those entries
/// at once; it gives up as soon as a newer folder is wanted.
pub(super) fn read(
    path: &str,
    hidden: bool,
    generation: u64,
    released: bool,
    loads: [bool; 4],
) -> Option<Answer> {
    let table = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let mounts = Mounts::parse(&table);
    // Listing names that are not UTF-8 carry an encoded tail.
    let folder = flea::bytename::text_path(path).into_owned();
    let folder = if released {
        folder
    } else {
        match mounts.resolve(&folder, loads) {
            Ok(Some((resolved, _))) => resolved,
            Ok(None) => return Some(Answer::Held),
            Err(error) => return Some(Answer::Failed(error.to_string())),
        }
    };
    if WANTED.load(Ordering::Relaxed) != generation {
        return None;
    }
    let mut entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) => return Some(Answer::Failed(error.to_string())),
    };
    let mut kept = BinaryHeap::with_capacity(MAX_ENTRIES + 1);
    let mut total = 0;
    let mut followed = 0;
    loop {
        if WANTED.load(Ordering::Relaxed) != generation {
            return None;
        }
        let Some(entry) = entries.next() else { break };
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if !hidden && name.starts_with('.') {
            continue;
        }
        // A link is followed only for the first MAX_FOLLOWED, so a folder of thousands of links costs no more
        // target checks than the rows it can show.
        let dir = entry.file_type().is_ok_and(|kind| {
            kind.is_dir()
                || (kind.is_symlink() && followed < MAX_FOLLOWED && {
                    followed += 1;
                    mounts
                        .resolve(&entry.path(), loads)
                        .ok()
                        .flatten()
                        .is_some_and(|(_, metadata)| metadata.is_dir())
                })
        });
        total += 1;
        kept.push(Ranked {
            key: (dir, name.to_lowercase()),
            entry: (name, dir),
        });
        // The heap's greatest is the entry listed last, so dropping it keeps the first MAX_ENTRIES.
        if kept.len() > MAX_ENTRIES {
            kept.pop();
        }
    }
    let entries = kept
        .into_sorted_vec()
        .into_iter()
        .map(|ranked| ranked.entry)
        .collect();
    Some(Answer::Listed(entries, total))
}
