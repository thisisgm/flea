use super::{filter, Activation, CursorMove, Drawn, Held, Picker, Refresh, Viewport};
use crate::g2::picker_listing::{refresh_viewport::ViewportLayout, view::ListingView, Facts};
use flea::protocol::RowFacts;

#[cfg(test)]
thread_local! {
    pub(in super::super) static RESOLUTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Copy)]
pub(in super::super) struct ResolvedCursor {
    pub(super) layout: ViewportLayout,
    scroll: f32,
    revision: u64,
    pub(super) cursor: usize,
    pub(super) rank: Option<usize>,
}

impl Refresh {
    pub(super) fn resolve_cursor(
        &mut self,
        previous: usize,
        drawn: Option<&Drawn>,
        total: usize,
        query: &str,
        view: &ListingView,
    ) -> ResolvedCursor {
        let layout = view.viewport_layout(
            filter::shown_total(drawn.map(Drawn::rows), total),
            self.tagged,
        );
        let scroll = view.scroll_y();
        let revision = view.scroll_revision();
        if let Some(at) = self.resolved
            && at.layout == layout
            && at.scroll == scroll
            && at.revision == revision
        {
            return at;
        }
        let cursor = self.cursor(previous, drawn, total, query);
        let at = ResolvedCursor {
            layout,
            scroll,
            revision,
            cursor,
            rank: rank_of(drawn, cursor),
        };
        self.resolved = Some(at);
        at
    }

    fn cursor(&self, previous: usize, drawn: Option<&Drawn>, total: usize, query: &str) -> usize {
        #[cfg(test)]
        RESOLUTIONS.with(|count| count.set(count.get() + 1));
        let shown = drawn.map(Drawn::rows);
        if matches!(&self.activation, Some(Activation::Named { query: target, .. }) if target == query)
            && let Some(row) = self.anchor_row
            && row < total
            && rank_of(drawn, row).is_some()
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
                .filter(|_| rank_of(drawn, cursor).is_none())
                .and_then(|rows| {
                    let at = if drawn.is_some_and(|hits| hits.narrowed.exact.is_empty()) {
                        ranked
                    } else {
                        rows.partition_point(|&row| row < cursor).min(last)
                    };
                    rows.get(at).copied()
                })
                .unwrap_or(cursor),
            None if rank_of(drawn, cursor).is_none() => filter::at(shown, 0).unwrap_or(cursor),
            None => cursor,
        }
    }

    pub(super) fn same_row(
        &self,
        landed: Option<&str>,
        shown: Option<&[usize]>,
        rank: Option<usize>,
        total: usize,
    ) -> bool {
        landed.is_some()
            && rank.is_some()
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

fn rank_of(drawn: Option<&Drawn>, row: usize) -> Option<usize> {
    match drawn {
        None => Some(row),
        Some(hits) if !hits.narrowed.exact.is_empty() => hits.rows().binary_search(&row).ok(),
        Some(hits) => hits.rows().iter().position(|&index| index == row),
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
