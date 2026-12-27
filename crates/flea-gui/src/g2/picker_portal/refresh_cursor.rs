use super::{filter, Activation, CursorMove, Drawn, Held, Refresh};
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
                    hits.query == self.query && hits.narrowed.exact.is_empty()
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
        focused: Option<&str>,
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
                None => focused == landed,
            }
    }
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
