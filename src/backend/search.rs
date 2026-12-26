// The subtree walk behind a search request, ticked a slice at a time so a cancel is never blocked.
use crate::backend::fuzzy::{rank_order, Fuzzy};
use crate::backend::listing::Listing;
use flea::bytename::ExactText as _;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

// One tick reads this many directories before the loop looks at its channel again, the same "one at a time" idea dirsize uses.
const DIRS_PER_TICK: usize = 4;

pub struct Search {
    root: PathBuf,
    // Folded once by Fuzzy, because the comparison runs once per entry and the query never changes mid-walk.
    fuzzy: Fuzzy,
    // Lowercased tag:<name> terms the query carried; every match must carry all of them.
    tags: Vec<String>,
    hidden: bool,
    // Directories still to read, each a path relative to root; the empty path is root itself.
    pending: Vec<PathBuf>,
    // One score per pushed match, in push order, so ranking is a permutation of the listing's spans.
    scores: Vec<i32>,
    tag_bound: Option<super::searchtags::Bound>,
    pub scanned: usize,
    pub started: Instant,
}

impl Search {
    pub fn new(root: &str, query: &str, hidden: bool) -> Search {
        let (tags, text) = split_query(query);
        Search {
            root: flea::bytename::exact(root),
            fuzzy: Fuzzy::new(&text),
            tags,
            hidden,
            pending: vec![PathBuf::new()],
            scores: Vec::new(),
            tag_bound: None,
            scanned: 0,
            started: Instant::now(),
        }
    }

    // Returns true when the walk is finished; the caller then writes the terminal line.
    pub fn step(&mut self, listing: &mut Listing) -> bool {
        for _ in 0..DIRS_PER_TICK {
            match self.pending.pop() {
                Some(rel) => self.read_one(&rel, listing),
                None => return true,
            }
        }
        self.pending.is_empty()
    }

    fn read_one(&mut self, rel: &Path, listing: &mut Listing) {
        let dir = if rel.as_os_str().is_empty() {
            self.root.clone()
        } else {
            self.root.join(rel)
        };
        let snap = super::iomount::mount_snapshot().ok();
        // One bound for opendir, getdents and d_type together, so a dead server costs one deadline, never one per entry.
        let owned = dir.clone();
        let show_hidden = self.hidden;
        let table = snap.as_ref().map(|snap| snap.table.as_ref());
        let (entries, hidden_names) = match match table {
            Some(table) => super::iomount::call_in(&dir, table, "search", move || {
                read_entries(&owned, show_hidden)
            }),
            None => super::iomount::call(&dir, "", "search", move || {
                read_entries(&owned, show_hidden)
            }),
        } {
            Ok(entries) => entries,
            _ => return,
        };
        let tagged = if self.tags.is_empty() {
            Vec::new()
        } else {
            let body = snap.as_ref().map_or("", |snap| &*snap.body);
            let bound = self
                .tag_bound
                .get_or_insert_with(|| super::searchtags::Bound::new(&self.root, body));
            super::searchtags::read_dir_tags(bound, rel, &entries, self.hidden)
        };
        for (i, (raw, is_dir)) in entries.into_iter().enumerate() {
            // corner: a dot-prefixed name is dropped before it is counted, matching scan.rs's own hidden rule.
            if !self.hidden && super::searchindex::is_hidden(&raw) {
                continue;
            }
            self.scanned += 1;
            let child = rel.join(&raw);
            let text = child.exact_text();
            // The tags were read in bounded chunks for the names this walk can match; an unread entry carries none.
            if !self.tags.is_empty() && !names_carry(&tagged[i], &self.tags) {
                if is_dir {
                    self.pending.push(child);
                }
                continue;
            }
            // The candidate is the whole relative path, not the base name, so one query can span a
            // separator: "dwnhelp" reaches "downloads/helper.txt", see docs/protocol.md "search".
            if let Some(score) = self.fuzzy.score(&flea::bytename::display(&text)) {
                // corner: skip rows and their scores when wire text exceeds 65,535 bytes or the arena would exceed u32::MAX bytes.
                let rule_hidden = hidden_names
                    .as_ref()
                    .is_some_and(|names| names.contains(raw.as_bytes()));
                if listing
                    .push_search_entry(&text, is_dir, rule_hidden)
                    .is_some()
                {
                    self.scores.push(score);
                }
            }
            // corner: a symlink reports its own type here, so a link to a directory is never descended and no loop is possible.
            if is_dir {
                self.pending.push(child);
            }
        }
    }

    // The walk appends in discovery order, so ranking is one permutation of the spans at the end and
    // the name arena never moves. Answers whether the row order changed, because a new order
    // invalidates every outstanding row index the same way a sort does.
    pub fn rank(&self, listing: &mut Listing) -> bool {
        // A listing this walk did not fill by itself is never reordered: the scores would name other rows.
        if self.scores.len() != listing.len() || listing.len() < 2 {
            return false;
        }
        // Take the buffer out so the comparator can borrow it while spans are moved, as sort.rs does.
        let names = std::mem::take(&mut listing.names);
        let spans = &listing.spans;
        let scores = &self.scores;
        let mut order: Vec<usize> = (0..spans.len()).collect();
        order.sort_by(|&a, &b| {
            let an = &names[spans[a].off as usize..spans[a].off as usize + spans[a].len as usize];
            let bn = &names[spans[b].off as usize..spans[b].off as usize + spans[b].len as usize];
            rank_order(scores[a], an, scores[b], bn)
        });
        let ranked: Vec<_> = order.iter().map(|&i| spans[i]).collect();
        listing.spans = ranked;
        listing.names = names;
        true
    }
}

// Sample input: "tag:Red holiday snaps" answers (["red"], "holiday snaps"); "dwnhelp" answers ([], "dwnhelp").
pub fn split_query(query: &str) -> (Vec<String>, String) {
    let mut tags = Vec::new();
    let mut words = Vec::new();
    for word in query
        .split(char::is_whitespace)
        .filter(|word| !word.is_empty())
    {
        // get answers None when byte 4 splits a character, so a multibyte word is never sliced there.
        let name = word
            .get(..4)
            .filter(|head| head.eq_ignore_ascii_case("tag:"))
            .map(|_| &word[4..]);
        if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
            tags.push(name.to_lowercase());
        } else {
            words.push(word);
        }
    }
    (tags, words.join(" "))
}

// The one rule for both searches: the names a file has hold every wanted tag, compared case-insensitively.
pub(crate) fn names_carry(have: &[String], tags: &[String]) -> bool {
    tags.iter()
        .all(|want| have.iter().any(|got| super::tags::name_matches(got, want)))
}

type DirectoryEntries = (
    Vec<(std::ffi::OsString, bool)>,
    Option<std::collections::HashSet<Vec<u8>>>,
);

// One directory as (name, is_dir) pairs plus optional .hidden names; d_type answers is_dir with no stat.
// Sample input: a directory holding "a.txt", a "sub" directory, and ".hidden" returns (entries, Some(names)).
fn read_entries(dir: &Path, show_hidden: bool) -> DirectoryEntries {
    // corner: an unreadable directory answers empty in silence, as scan.rs's phase one skips an unreadable entry.
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (out, None);
    };
    let mut has_dot_hidden = false;
    for entry in rd.flatten() {
        let name = entry.file_name();
        has_dot_hidden |= name == super::scan::dot_hidden::NAME;
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        out.push((name, is_dir));
    }
    let hidden_names = has_dot_hidden
        .then(|| super::scan::dot_hidden::read(dir))
        .flatten();
    if !show_hidden && let Some(names) = &hidden_names {
        out.retain(|(name, _)| !names.contains(name.as_bytes()));
    }
    (out, hidden_names)
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
