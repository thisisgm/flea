use super::super::{searchindex, Index, Matcher, Session};
use crate::backend::searchtags::{Tags, Terms};
use std::collections::VecDeque;
use std::mem::size_of;

const PREFIXES: usize = 6;
const MAX_BYTES: usize = 8 * 1024 * 1024;

// A full row scan can run in parallel, so broad extensions can be cheaper that way.
pub(super) fn worth_narrowing(index: &Index, candidates: usize) -> bool {
    index.len() < searchindex::PARALLEL_ROWS_AT || candidates <= index.len() / 2
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Narrowing {
    All,
    Strict,
}

pub(super) struct Prefix {
    query: String,
    pub(super) rows: Vec<u32>,
    pub(super) typos: bool,
}

impl Prefix {
    fn bytes(&self) -> usize {
        self.query.capacity() + self.rows.capacity() * size_of::<u32>()
    }
}

#[derive(Default)]
pub(in crate::backend) struct History {
    snapshot: Option<(u64, usize, bool)>,
    prefixes: VecDeque<Prefix>,
    #[cfg(test)]
    pub(in crate::backend::searchsession) drop_probe: Option<std::sync::Arc<()>>,
}

impl History {
    fn matches(&self, index: &Index, hidden: bool) -> bool {
        self.snapshot == Some((index.epoch, index.len(), hidden)) && index.partial.is_none()
    }

    // Check under the same lock used for scoring, so a patch cannot move row IDs between the two.
    pub(super) fn sync(&mut self, index: &Index, hidden: bool, settled: bool) -> bool {
        if settled && self.matches(index, hidden) {
            return true;
        }
        self.clear_prefixes();
        self.snapshot = settled.then(|| (index.epoch, index.len(), hidden));
        false
    }

    pub(super) fn clear_prefixes(&mut self) {
        self.prefixes = VecDeque::new();
    }

    pub(super) fn backspace(&mut self, last: &str, query: &str) -> Option<Prefix> {
        if query == last || !last.starts_with(query) {
            return None;
        }
        let at = self
            .prefixes
            .iter()
            .rposition(|entry| entry.query == query)?;
        self.prefixes.truncate(at + 1);
        self.prefixes.pop_back()
    }

    pub(super) fn remember(&mut self, last: &str, query: &str, rows: Vec<u32>, typos: bool) {
        self.prefixes
            .retain(|entry| query.starts_with(&entry.query));
        if last.is_empty() || last == query || !query.starts_with(last) {
            return;
        }
        let prefix = Prefix {
            query: last.to_owned(),
            rows,
            typos,
        };
        let bytes = prefix.bytes();
        if bytes > MAX_BYTES - size_of::<Prefix>() {
            return;
        }
        self.prefixes.push_back(prefix);
        let mut retained = self.prefixes.capacity() * size_of::<Prefix>()
            + self.prefixes.iter().map(Prefix::bytes).sum::<usize>();
        while self.prefixes.len() > PREFIXES || retained > MAX_BYTES {
            let dropped = self.prefixes.pop_front().unwrap();
            retained -= dropped.bytes();
        }
        if self.prefixes.is_empty() {
            self.clear_prefixes();
        }
    }

    #[cfg(test)]
    pub(in crate::backend::searchsession) fn is_empty(&self) -> bool {
        self.prefixes.capacity() == 0
    }
}

impl Session {
    // A typo budget increase can admit new typo rows, but a strict match must also match its prefix.
    pub(super) fn narrowing(&self, query: &str, terms: &Terms) -> Option<Narrowing> {
        if self.walking()
            || self.standing_while_walking
            || !self.tags.narrows(&self.last_query, query)
        {
            return None;
        }
        let before = Tags::terms(&self.last_query);
        if Matcher::can_narrow(&before.text, &terms.text) {
            return Some(Narrowing::All);
        }
        (terms.tags.is_empty()
            && !terms.text.contains('/')
            && !terms.text.chars().any(char::is_whitespace))
        .then_some(Narrowing::Strict)
    }

    // Complete, small extensions cost less than the worker hop.
    pub(crate) fn answers_small(&self, query: &str) -> bool {
        let terms = Tags::terms(query);
        terms.tags.is_empty()
            && self.last_typos
            && self.last_matches.len() < searchindex::PARALLEL_SCORE_AT
            && self.narrowing(query, &terms) == Some(Narrowing::All)
            && self
                .history
                .matches(&self.index.lock().unwrap(), self.hidden)
    }
}

#[cfg(test)]
#[path = "searchhistory_tests.rs"]
mod tests;

#[test]
fn search_history_bounds_retained_allocations() {
    let mut history = History::default();
    for len in 1..=PREFIXES + 1 {
        let query = "r".repeat(len + 1);
        history.remember(
            &query[..len],
            &query,
            Vec::with_capacity(MAX_BYTES / size_of::<u32>() / 2),
            true,
        );
    }
    let retained = history.prefixes.capacity() * size_of::<Prefix>()
        + history.prefixes.iter().map(Prefix::bytes).sum::<usize>();
    assert!(retained <= MAX_BYTES);
    assert_eq!(history.prefixes.len(), 1);
    assert_eq!(history.prefixes[0].query.len(), PREFIXES + 1);
}
