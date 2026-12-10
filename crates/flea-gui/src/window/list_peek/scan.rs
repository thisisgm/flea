use super::{Answer, WANTED};
use crate::window::list_mount::Mounts;
use std::{
    collections::BinaryHeap,
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

/// Entries a folder preview lists at most; the count above them is the real one.
pub(super) const MAX_ENTRIES: usize = 500;

/// An entry in the order the preview lists them, folders first, then by name without case.
/// As in the listing, a link ranks by its own type; its target is checked only once it is kept.
#[derive(PartialEq, Eq)]
struct Ranked {
    key: (bool, String),
    entry: (String, bool),
    /// The entry's own path, kept for a link alone.
    link: Option<PathBuf>,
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
    loop {
        if WANTED.load(Ordering::Relaxed) != generation {
            return None;
        }
        let Some(entry) = entries.next() else { break };
        let Ok(entry) = entry else { continue };
        // Names that are not UTF-8 keep their exact bytes in an encoded tail, as the listing's names do.
        let name = flea::bytename::name_text(entry.file_name().as_bytes()).into_owned();
        if !hidden && name.starts_with('.') {
            continue;
        }
        // The entry's own type only: no target is looked at while the folder is walked.
        let kind = entry.file_type().ok();
        let dir = kind.is_some_and(|kind| kind.is_dir());
        total += 1;
        kept.push(Ranked {
            key: (dir, name.to_lowercase()),
            entry: (name, dir),
            link: kind
                .is_some_and(|kind| kind.is_symlink())
                .then(|| entry.path()),
        });
        // The heap's greatest is the entry listed last, so dropping it keeps the first MAX_ENTRIES.
        if kept.len() > MAX_ENTRIES {
            kept.pop();
        }
    }
    let entries = shown_entries(kept.into_sorted_vec(), |link| {
        WANTED.load(Ordering::Relaxed) == generation
            && mounts
                .resolve(link, loads)
                .ok()
                .flatten()
                .is_some_and(|(_, metadata)| metadata.is_dir())
    });
    if WANTED.load(Ordering::Relaxed) != generation {
        return None;
    }
    Some(Answer::Listed(entries, total))
}

/// The kept entries in order; only a kept link has its target checked, to draw it as a folder.
fn shown_entries(
    kept: Vec<Ranked>,
    mut linked_dir: impl FnMut(&Path) -> bool,
) -> Vec<(String, bool)> {
    kept.into_iter()
        .map(|ranked| {
            let (name, dir) = ranked.entry;
            let dir = dir || ranked.link.as_deref().is_some_and(&mut linked_dir);
            (name, dir)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{shown_entries, Ranked};

    #[test]
    fn only_kept_links_have_their_targets_checked() {
        let ranked = |name: &str, dir: bool, link: bool| Ranked {
            key: (dir, name.to_lowercase()),
            entry: (name.to_owned(), dir),
            link: link.then(|| std::path::PathBuf::from("/folder").join(name)),
        };
        let kept = vec![
            ranked("docs", true, false),
            ranked("a-link", false, true),
            ranked("notes.txt", false, false),
            ranked("z-link", false, true),
        ];
        let mut checked = Vec::new();
        let entries = shown_entries(kept, |name| {
            checked.push(name.to_string_lossy().into_owned());
            name == std::path::Path::new("/folder/a-link")
        });
        assert_eq!(checked, ["/folder/a-link", "/folder/z-link"]);
        assert_eq!(
            entries,
            [
                ("docs".to_owned(), true),
                ("a-link".to_owned(), true),
                ("notes.txt".to_owned(), false),
                ("z-link".to_owned(), false),
            ]
        );
    }
}
