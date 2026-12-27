use super::{filter, Activation, CursorMove, Drawn, Held, Picker, Refresh, Viewport};
use crate::g2::picker_listing::{view::ListingView, Facts};
use flea::protocol::RowFacts;
use std::ops::Range;

impl Refresh {
    pub(super) fn cursor(
        &self,
        previous: usize,
        drawn: Option<&Drawn>,
        total: usize,
        query: &str,
    ) -> usize {
        let shown = drawn.map(Drawn::rows);
        if matches!(&self.activation, Some(Activation::Named { query: target, .. }) if target == query)
            && let Some(row) = self.anchor_row
            && row < total
            && filter::cursor_shown(shown, Some(row))
        {
            return row;
        }
        let cursor = self
            .anchor_row
            .unwrap_or(previous)
            .min(total.saturating_sub(1));
        let last = filter::shown_total(shown, total).saturating_sub(1);
        let ranked = self.visible_cursor.unwrap_or(0).min(last);
        match &self.moved {
            Some(CursorMove::End { .. }) => filter::at(shown, last).unwrap_or(cursor),
            Some(CursorMove::Position { .. }) => filter::at(shown, ranked).unwrap_or(cursor),
            _ if self.anchor_row.is_none()
                && drawn.is_some_and(|hits| {
                    hits.query == self.query
                        && (hits.narrowed.exact.is_empty()
                            || self.anchor_name.is_none() && self.visible_cursor.is_some())
                }) =>
            {
                filter::at(shown, ranked).unwrap_or(cursor)
            }
            Some(CursorMove::Named(_)) => shown
                .filter(|rows| !rows.contains(&cursor))
                .and_then(|rows| {
                    let at = if drawn.is_some_and(|hits| hits.narrowed.exact.is_empty()) {
                        ranked
                    } else {
                        rows.partition_point(|&row| row < cursor).min(last)
                    };
                    rows.get(at).copied()
                })
                .unwrap_or(cursor),
            None => filter::cursor_after(shown, cursor).unwrap_or(cursor),
        }
    }

    pub(super) fn same_row(
        &self,
        landed: Option<&str>,
        shown: Option<&[usize]>,
        cursor: usize,
        total: usize,
    ) -> bool {
        landed.is_some()
            && filter::cursor_shown(shown, Some(cursor))
            && match &self.moved {
                Some(CursorMove::Named(name)) => landed == Some(name.as_str()),
                Some(CursorMove::Position { previous }) => {
                    self.visible_cursor
                        .is_some_and(|at| at < filter::shown_total(shown, total))
                        && landed != previous.as_deref()
                }
                Some(CursorMove::End { .. }) => true,
                None => self.anchor_name.as_deref() == landed,
            }
    }
}

impl Viewport {
    pub(super) fn reveals(
        &self,
        revision: u64,
        same_row: bool,
        shown: Option<&[usize]>,
        cursor: usize,
        query: &str,
    ) -> bool {
        match *self {
            Self::Move(at) => at == revision && same_row,
            Self::Filter { revision: at, rank } => {
                at == revision
                    && shown.is_some()
                    && (!same_row
                        || rank.is_some_and(|rank| filter::at(shown, rank) != Some(cursor)))
            }
            Self::Clear(at) => at == revision && query.is_empty(),
            _ => false,
        }
    }
}

pub(super) fn visible_rank(view: &ListingView) -> Option<usize> {
    view.visible_cursor_offset()?;
    filter::view_of(view.shown(), view.listing().cursor())
}

pub(super) fn window_start(
    held: &Held,
    shown: Option<&[usize]>,
    cursor: Option<usize>,
    visible: Range<usize>,
    count: usize,
) -> Option<usize> {
    if filter::shown_total(shown, held.total) == 0 {
        return None;
    }
    let mut rows = visible.filter_map(|at| filter::at(shown, at)).chain(cursor);
    let first = rows.next()?;
    let (first, last) = rows.fold((first, first), |(first, last), row| {
        (first.min(row), last.max(row))
    });
    // Widely spaced matches can span more than one bounded backend window.
    let (first, last) = if last - first >= count {
        let anchor = cursor.unwrap_or(first);
        (anchor, anchor)
    } else {
        (first, last)
    };
    if held.row(first).is_some() && held.row(last).is_some() {
        return None;
    }
    Some(first.saturating_sub((count - (last - first + 1)) / 2))
}

impl Picker {
    pub(in super::super) fn refresh_facts(&mut self, facts: &mut Facts, cx: &gpui::App) {
        if self.refresh_target_missing() {
            facts.cursor_file = None;
        }
        if facts.failed || facts.total == 0 && self.browse.refresh.is_none() {
            self.browse.focused = None;
            return;
        }
        let view = self.browse.listing.read(cx);
        let held = view.listing().held();
        if self.browse.refresh.is_some() {
            facts.state = "loading";
            facts.cursor_file = if !self.refresh_target_missing()
                && self.refresh_query_drawn()
                && filter::cursor_shown(view.shown(), Some(facts.cursor))
            {
                self.focused_or_held(facts.cursor, &held)
                    .filter(|row| !row.dir)
                    .map(|row| row.name.clone())
            } else {
                None
            };
            return;
        }
        self.browse.focused = self
            .focused_or_held(facts.cursor, &held)
            .map(|row| (facts.cursor, row.clone()));
        if !self.refresh_target_missing()
            && !self.search.owner.active()
            && filter::cursor_shown(view.shown(), Some(facts.cursor))
            && let Some((_, row)) = &self.browse.focused
            && !row.dir
        {
            facts.cursor_file = Some(row.name.clone());
        }
    }

    pub(in super::super) fn focused_or_held<'a>(
        &'a self,
        index: usize,
        held: &'a Held,
    ) -> Option<&'a RowFacts> {
        held.row(index).or_else(|| {
            self.browse
                .focused
                .as_ref()
                .filter(|(cursor, _)| *cursor == index && !self.search.owner.active())
                .map(|(_, row)| row)
        })
    }
}
