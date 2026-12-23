// What two Trash lists say about one path: the entries it had, and the one a call just added.
use super::Entry;
use std::path::Path;

// The URIs a list held for one original path, which is what tells a later list's new entry from the old ones.
pub(crate) fn uris_at(list: &[Entry], path: &Path) -> Vec<String> {
    list.iter()
        .filter(|e| e.original == path)
        .map(|e| e.uri.clone())
        .collect()
}

// Only an entry that was not already in the Trash before a call can be one that call put there.
// Indexed once for a batch, so a thousand files into a Trash of thousands never compare list with list.
pub(crate) struct NewEntries<'a> {
    first: foldhash::HashMap<&'a Path, &'a Entry>,
}

impl<'a> NewEntries<'a> {
    pub(crate) fn between(before: &[Entry], after: &'a [Entry]) -> Self {
        let held: foldhash::HashSet<&str> = before.iter().map(|entry| entry.uri.as_str()).collect();
        let mut first = foldhash::HashMap::default();
        for entry in after
            .iter()
            .filter(|entry| !held.contains(entry.uri.as_str()))
        {
            first.entry(entry.original.as_path()).or_insert(entry);
        }
        NewEntries { first }
    }

    // The first new entry in the later list's own order.
    pub(crate) fn first(&self, path: &Path) -> Option<&'a Entry> {
        self.first.get(path).copied()
    }
}

#[cfg(test)]
pub(crate) fn newest_entry_for(before: &[Entry], after: &[Entry], path: &Path) -> Option<Entry> {
    NewEntries::between(before, after).first(path).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn listed(uri: usize, path: usize) -> Entry {
        Entry {
            original: PathBuf::from(format!("/files/{path}")),
            uri: format!("trash:///{uri}"),
            before: Vec::new(),
            trashed_at: String::new(),
            folder: None,
        }
    }

    #[test]
    fn the_index_names_what_comparing_both_lists_names() {
        // Paths repeat, a uri repeats in one list, and the held ones are spread through the later list.
        let before: Vec<Entry> = (0..60).map(|row| listed(row * 3, row % 7)).collect();
        let mut after: Vec<Entry> = (0..200).map(|row| listed(row, (row * 5) % 13)).collect();
        after.push(listed(1, 99));
        after.push(listed(0, 98));
        let index = NewEntries::between(&before, &after);
        for path in 0..101 {
            let path = PathBuf::from(format!("/files/{path}"));
            let walked = after
                .iter()
                .find(|e| e.original == path && !before.iter().any(|b| b.uri == e.uri));
            assert_eq!(index.first(&path), walked, "{path:?}");
        }
    }

    #[test]
    fn a_path_is_matched_as_the_same_path_spelled_another_way() {
        let after = [listed(1, 4)];
        let index = NewEntries::between(&[], &after);
        assert!(
            index.first(Path::new("/files//4/")).is_some(),
            "Path compares by component, and so does the index"
        );
    }

    // Before and after for one batch: the walk every path used to repeat, and the index built once.
    #[test]
    #[ignore = "timing evidence, run explicitly with --ignored --nocapture"]
    fn entry_lookup_latency() {
        let before: Vec<Entry> = (0..5000).map(|row| listed(row, row)).collect();
        let after: Vec<Entry> = (0..6000).map(|row| listed(row, row)).collect();
        let paths: Vec<PathBuf> = after[5000..]
            .iter()
            .map(|entry| entry.original.clone())
            .collect();
        for run in 1..=5 {
            let started = std::time::Instant::now();
            let walked = paths
                .iter()
                .filter_map(|path| {
                    after
                        .iter()
                        .find(|e| e.original == *path && !before.iter().any(|b| b.uri == e.uri))
                })
                .count();
            let walk = started.elapsed();
            let started = std::time::Instant::now();
            let index = NewEntries::between(&before, &after);
            let indexed = paths.iter().filter_map(|path| index.first(path)).count();
            println!(
                "ENTRY_LOOKUP run={run} walk={walk:?} index={:?}",
                started.elapsed()
            );
            assert_eq!((walked, indexed), (1000, 1000));
        }
    }
}
