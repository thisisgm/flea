// Ranking one Go to answer: exact leaves first, 0-edit fuzzy next, bounded typos last, scattered noise dropped.
use super::{Source, Suggestion};
use flea::ui_logic_listing_filter::{Close, Matcher};
use std::{cmp::Ordering, collections::HashSet, path::PathBuf};

const SOURCE_ROWS: usize = 5;
// Past its first character a match has to earn, on average, what one character of a folder's own name earns.
const MIN_SCORE_PER_CHARACTER: i32 = 4;

pub(super) struct Entry {
    pub(super) path: String,
    pub(super) text: String,
    pub(super) target: PathBuf,
    pub(super) source: Source,
    pub(super) at: usize,
    pub(super) frecency: f64,
}

impl Entry {
    fn suggestion(&self) -> Suggestion {
        Suggestion {
            path: self.path.clone(),
            display: self.text.clone(),
            target: self.target.clone(),
            source: self.source,
        }
    }
}

struct Ranked<'a> {
    entry: &'a Entry,
    own: bool,
    edits: u8,
    runs: usize,
    score: i32,
}

impl<'a> Ranked<'a> {
    fn exact(entry: &'a Entry, own: bool) -> Self {
        Self {
            entry,
            own,
            edits: 0,
            runs: 1,
            score: i32::MAX,
        }
    }

    fn close(entry: &'a Entry, own: bool, close: &Close, floor: i32) -> Option<Self> {
        if close.edits == 0 && close.score < floor {
            return None;
        }
        Some(Self {
            entry,
            own,
            edits: close.edits,
            runs: close.runs.len().max(1),
            score: close.score,
        })
    }
}

fn before(a: &Ranked<'_>, b: &Ranked<'_>) -> Ordering {
    a.edits
        .cmp(&b.edits)
        .then(b.own.cmp(&a.own))
        .then(a.runs.cmp(&b.runs))
        .then(b.score.cmp(&a.score))
        .then(b.entry.frecency.total_cmp(&a.entry.frecency))
        .then(a.entry.source.cmp(&b.entry.source))
        .then(a.entry.at.cmp(&b.entry.at))
}

pub(super) fn rows(
    entries: &[Entry],
    query: &str,
    out: &mut Vec<Suggestion>,
    seen: &mut HashSet<PathBuf>,
) {
    let mut taken = [0usize; 3];
    if query.is_empty() {
        for entry in entries {
            if taken[entry.source as usize] >= SOURCE_ROWS {
                continue;
            }
            if push(out, entry.suggestion(), seen) {
                taken[entry.source as usize] += 1;
            }
        }
        return;
    }
    let Some(mut matcher) = Matcher::new(query) else {
        return;
    };
    let floor = (query.chars().count() as i32 - 1) * MIN_SCORE_PER_CHARACTER;
    let mut found: Vec<Ranked<'_>> = Vec::new();
    for entry in entries {
        let leaf = entry.text.rsplit('/').next().unwrap_or(&entry.text);
        if matcher.exact(leaf).is_some() {
            found.push(Ranked::exact(entry, true));
        } else if matcher.exact(&entry.text).is_some() {
            found.push(Ranked::exact(entry, false));
        } else {
            // One rank per folder, the better of its own name and its whole path, so no folder fills two of a source's rows.
            let own = matcher.close(leaf).and_then(|close| Ranked::close(entry, true, &close, floor));
            let whole = matcher.close(&entry.text).and_then(|close| Ranked::close(entry, false, &close, floor));
            found.extend(own.into_iter().chain(whole).min_by(before));
        }
    }
    found.sort_by(|a, b| before(a, b));
    for ranked in found {
        let entry = ranked.entry;
        if taken[entry.source as usize] >= SOURCE_ROWS {
            continue;
        }
        if push(out, entry.suggestion(), seen) {
            taken[entry.source as usize] += 1;
        }
    }
}

// False when the folder is already listed or cannot be opened, so it takes none of its source's rows.
pub(super) fn push(
    out: &mut Vec<Suggestion>,
    row: Suggestion,
    seen: &mut HashSet<PathBuf>,
) -> bool {
    if row.target.as_os_str().as_encoded_bytes().contains(&0) || !seen.insert(row.target.clone()) {
        return false;
    }
    out.push(row);
    true
}
