use super::{Keyboard, Seat};
use crate::window::pane::PaneHost;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RowIdentity {
    name: String,
    source: String,
    dir: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TargetSet {
    Cursor(RowIdentity),
    Marked {
        selected_len: usize,
        rows: Vec<RowIdentity>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TargetProof {
    ScopeOnly,
    Targets(Option<TargetSet>),
}

#[derive(Clone, Debug)]
pub(super) struct SequenceRow {
    pane: u64,
    moves: usize,
    listing: u64,
    rows_rev: u64,
    proof: TargetProof,
}

fn has_concrete_source(row: &flea::protocol::RowFacts) -> bool {
    row.source
        .as_deref()
        .is_some_and(|source| !source.is_empty())
}

fn row_identity(row: &flea::protocol::RowFacts) -> Option<RowIdentity> {
    let source = row.source.as_ref().filter(|source| !source.is_empty())?;
    Some(RowIdentity {
        name: row.name.clone(),
        source: source.clone(),
        dir: row.dir,
    })
}

fn visit_filtered_marks(host: &PaneHost, shown: &[usize], mut visit: impl FnMut(usize) -> bool) {
    if host.selected.len() <= shown.len() {
        for &index in &host.selected {
            if host.row_shown(index) && !visit(index) {
                return;
            }
        }
    } else {
        for &index in shown {
            if host.selected.binary_search(&index).is_ok() && !visit(index) {
                return;
            }
        }
    }
}

fn row_matches(row: &flea::protocol::RowFacts, expected: &RowIdentity) -> bool {
    row.dir == expected.dir
        && row.name == expected.name
        && row.source.as_deref() == Some(expected.source.as_str())
}

fn match_expected_row(
    expected: &[RowIdentity],
    seen: &mut [u64],
    row: &flea::protocol::RowFacts,
) -> bool {
    let Some(source) = row.source.as_deref().filter(|source| !source.is_empty()) else {
        return false;
    };
    let key = (row.name.as_str(), source, row.dir);
    let Ok(mut pos) = expected
        .binary_search_by(|item| (item.name.as_str(), item.source.as_str(), item.dir).cmp(&key))
    else {
        return false;
    };
    while pos > 0 && row_matches(row, &expected[pos - 1]) {
        pos -= 1;
    }
    while pos < expected.len() && row_matches(row, &expected[pos]) {
        let bit = 1u64 << (pos % 64);
        if seen[pos / 64] & bit == 0 {
            seen[pos / 64] |= bit;
            return true;
        }
        pos += 1;
    }
    false
}

fn targets_match(host: &PaneHost, expected: &TargetSet) -> bool {
    if host.nav.has_pending_locate() || host.pane.busy() {
        return false;
    }
    let held = &host.pane.held;
    match expected {
        TargetSet::Cursor(expected_row) => {
            host.selected.is_empty()
                && held.total > 0
                && host.row_shown(host.pane.cursor)
                && held
                    .row(host.pane.cursor)
                    .is_some_and(|row| row_matches(row, expected_row))
        }
        TargetSet::Marked { selected_len, rows } => {
            if host.selected.len() != *selected_len
                || host.selected.is_empty()
                || rows.is_empty()
                || rows.len() > held.rows.len()
            {
                return false;
            }
            let mut stack_seen = [0u64; 8];
            let mut heap_seen;
            let seen: &mut [u64] = if rows.len() <= stack_seen.len() * 64 {
                &mut stack_seen[..rows.len().div_ceil(64)]
            } else {
                heap_seen = vec![0u64; rows.len().div_ceil(64)];
                &mut heap_seen
            };
            let mut matched = 0usize;
            let mut valid = true;
            if let Some(shown) = host.filter.shown.as_deref() {
                visit_filtered_marks(host, shown, |index| {
                    if held
                        .row(index)
                        .is_some_and(|row| match_expected_row(rows, seen, row))
                    {
                        matched += 1;
                        true
                    } else {
                        valid = false;
                        false
                    }
                });
            } else {
                if host.selected.len() != rows.len() {
                    return false;
                }
                for &index in &host.selected {
                    if held
                        .row(index)
                        .is_some_and(|row| match_expected_row(rows, seen, row))
                    {
                        matched += 1;
                    } else {
                        return false;
                    }
                }
            }
            valid && matched == rows.len()
        }
    }
}

fn capture_targets(host: &PaneHost) -> Option<TargetSet> {
    if host.nav.has_pending_locate() || host.pane.busy() {
        return None;
    }
    let held = &host.pane.held;
    if !host.selected.is_empty() {
        let limit = held.rows.len();
        if limit == 0 {
            return None;
        }
        if let Some(shown) = host.filter.shown.as_deref() {
            let mut count = 0usize;
            let mut valid = true;
            visit_filtered_marks(host, shown, |index| {
                count += 1;
                if count > limit || !held.row(index).is_some_and(has_concrete_source) {
                    valid = false;
                    return false;
                }
                true
            });
            if !valid || count == 0 {
                return None;
            }
            let mut rows = Vec::with_capacity(count);
            visit_filtered_marks(host, shown, |index| {
                if let Some(identity) = held.row(index).and_then(row_identity) {
                    rows.push(identity);
                }
                true
            });
            if rows.len() != count {
                return None;
            }
            rows.sort();
            return Some(TargetSet::Marked {
                selected_len: host.selected.len(),
                rows,
            });
        }
        if host.selected.len() > limit {
            return None;
        }
        for &index in &host.selected {
            if !held.row(index).is_some_and(has_concrete_source) {
                return None;
            }
        }
        let mut rows = Vec::with_capacity(host.selected.len());
        for &index in &host.selected {
            rows.push(row_identity(held.row(index)?)?);
        }
        rows.sort();
        return Some(TargetSet::Marked {
            selected_len: host.selected.len(),
            rows,
        });
    }
    if held.total == 0 || !host.row_shown(host.pane.cursor) {
        return None;
    }
    let cursor = row_identity(held.row(host.pane.cursor)?)?;
    Some(TargetSet::Cursor(cursor))
}

impl Keyboard {
    pub(crate) fn capture_sequence_path(&mut self, path: &str) {
        if self.sequence_path != path {
            self.sequence_path.clear();
            self.sequence_path.push_str(path);
        }
    }

    pub(crate) fn capture_sequence_row(&mut self, host: &PaneHost) {
        self.capture_sequence_path(host.pane.path());
        let target_bound = self
            .sequence
            .pending()
            .is_none_or(|(action, _)| action == "cutArm");
        let proof = if target_bound {
            TargetProof::Targets(capture_targets(host))
        } else {
            TargetProof::ScopeOnly
        };
        self.sequence_row = Some(SequenceRow {
            pane: host.pane.identity(),
            moves: host.pane.moves,
            listing: host.pane.held.listing as u64,
            rows_rev: host.pane.rows_rev,
            proof,
        });
    }

    pub(crate) fn clear_sequence_row(&mut self) {
        self.sequence_row = None;
    }

    pub(crate) fn refresh_sequence_row(&mut self, host: &PaneHost, seat: Seat) -> (bool, bool) {
        let Some(armed) = &self.sequence_row else {
            return (false, false);
        };
        let pane = &host.pane;
        let same_scope = armed.pane == pane.identity()
            && armed.moves == pane.moves
            && self.sequence_path == pane.path();
        let renumbered = armed.listing != seat.listing;
        let snapshot_changed = renumbered || armed.rows_rev != pane.rows_rev;
        let same_targets = if !same_scope {
            false
        } else if !snapshot_changed {
            true
        } else {
            match &armed.proof {
                TargetProof::ScopeOnly => true,
                TargetProof::Targets(Some(expected)) => targets_match(host, expected),
                TargetProof::Targets(None) => false,
            }
        };
        if let Some((_, previous)) = self.sequence.pending() {
            let seq_renumbered = previous.listing != seat.listing;
            let seq_changed = seq_renumbered || snapshot_changed;
            if !same_scope || (seq_changed && !same_targets) {
                self.disarm();
            } else if seq_changed {
                if seq_renumbered {
                    self.sequence.refresh_seat(seat);
                }
                if let Some(row) = &mut self.sequence_row {
                    row.listing = seat.listing;
                    row.rows_rev = pane.rows_rev;
                }
            }
        } else if !same_scope || (snapshot_changed && !same_targets) {
            self.sequence_row = None;
        } else if snapshot_changed && let Some(row) = &mut self.sequence_row {
            row.listing = seat.listing;
            row.rows_rev = pane.rows_rev;
        }
        (same_scope, same_targets)
    }

    pub(crate) fn sequence_path(&self) -> &str {
        &self.sequence_path
    }
}

impl crate::state::Shell {
    pub(crate) fn sequence_seat(&self, host: &PaneHost) -> Seat {
        Seat {
            listing: host.pane.held.listing as u64,
            cursor: host.pane.cursor,
            selection: if host.selected.is_empty() {
                0
            } else {
                host.selected.print().max(1)
            },
            view: self.view as u64,
            focus: self.focus_side as u64,
        }
    }

    pub(crate) fn sync_sequence_after_listing(&mut self, side: usize) {
        if side != self.focus_side || self.keyboard.sequence_row.is_none() {
            return;
        }
        let Some(host) = &self.panes[side] else {
            return;
        };
        if host.pane.busy()
            || host.nav.pending_select.is_some()
            || host.nav.has_pending_locate()
            || (host.pane.held.total > 0 && host.pane.held.row(host.pane.cursor).is_none())
        {
            return;
        }
        let seat = self.sequence_seat(host);
        let (same_scope, same_targets) = self.keyboard.refresh_sequence_row(host, seat);
        self.operations
            .fileops
            .refresh_arm(seat, same_scope, same_targets);
        if self.operations.fileops.armed_at() == 0 && self.keyboard.pending().is_none() {
            self.keyboard.clear_sequence_row();
        }
    }
}
