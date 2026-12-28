//! A watch refresh keeps the chooser on its current folder and resolves its cursor by name.
use super::{find::FindReturn, find_input::MatchReturn, Picker};
use crate::{
    g2::{listing_filter::filter::Drawn, picker_listing::Listing},
    list::pane::Held,
};
use flea::{protocol::RowFacts, ui_logic_listing_filter as filter};
use gpui::Context;
use std::{collections::BTreeMap, time::Duration};

#[derive(Default, PartialEq, Eq)]
pub(super) enum RefreshTarget {
    #[default]
    Ready,
    Missing,
}

#[derive(PartialEq, Eq)]
pub(super) enum RefreshRows {
    AwaitingListing,
    AwaitingWindow(Vec<usize>),
    Ready,
}

pub(super) struct Refresh {
    query: String,
    visible_cursor: Option<usize>,
    anchor_name: Option<String>,
    pub(super) anchor_row: Option<usize>,
    pub(super) listing: Listing,
    pub(super) stamp: Option<usize>,
    pub(super) rows: RefreshRows,
    cursor_row: Option<(usize, RowFacts)>,
    pub(super) resolved: Option<cursor::ResolvedCursor>,
    visible_rows: BTreeMap<usize, RowFacts>,
    pub(super) tagged: bool,
    viewport: Viewport,
    dirty: bool,
    moved: Option<CursorMove>,
    activation: Option<Activation>,
}

enum Viewport {
    Stay,
    Anchor {
        offset: f32,
        scroll: f32,
        mode: &'static str,
    },
    Move(u64),
    Filter {
        revision: u64,
        rank: Option<usize>,
    },
    Clear(u64),
}

enum CursorMove {
    Named(String),
    Position { previous: Option<String> },
    End { previous: Option<String> },
}

enum Activation {
    Row(Option<MatchReturn>),
    Named {
        name: String,
        query: String,
        open: bool,
    },
}

impl Picker {
    pub(super) fn retry_stale_listing(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.browse.rows_stale() {
            return false;
        }
        if self.browse.refresh.is_none()
            && !self.search.owner.active()
            && !self.answered()
            && !self.accept_state().submitting()
        {
            self.refresh_folder(cx);
        }
        true
    }

    pub(super) fn refresh_folder(&mut self, cx: &mut Context<Self>) {
        if let Some(refresh) = &mut self.browse.refresh {
            refresh.dirty = true;
            return;
        }
        if self.browse.route.pending() {
            self.browse.refresh_after_route = true;
            return;
        }
        if self.browse.refresh_delay.is_some()
            || self.browse.in_flight > 0
            || self.backend_unavailable()
        {
            return;
        }
        self.browse.refresh_after_route = false;
        if self.take_current_find_window(cx)
            && let Some(matches) = self.drawn_match_return()
        {
            self.find.enter_after = Some(FindReturn::Refresh(matches));
        }
        let view = self.browse.listing.read(cx);
        let query_drawn = self.refresh_query_drawn();
        let visible_cursor = view
            .shown()
            .filter(|_| query_drawn)
            .and_then(|rows| filter::view_of(Some(rows), self.listing.cursor));
        let viewport = if !query_drawn {
            Viewport::Filter {
                revision: self.find.edit_scroll_revision,
                rank: cursor::visible_rank(view),
            }
        } else {
            view.visible_cursor_offset()
                .map_or(Viewport::Stay, |offset| Viewport::Anchor {
                    offset,
                    scroll: view.scroll_y(),
                    mode: view.view_mode(),
                })
        };
        let path = self.listing.location.clone();
        let anchor_name = self
            .browse
            .focused
            .as_ref()
            .map(|(_, row)| row.name.clone());
        let anchor = anchor_name
            .as_ref()
            .map(|name| flea::ui_logic_picker_portal::row_path(&path, name));
        let (line, staged) = self.browse.listing.update(cx, |view, _| {
            let first = view.window_size();
            let listing = view.listing_mut();
            let staged = listing.stage_refresh();
            let mut line = listing.request_line(first);
            if let Some(anchor) = &anchor {
                line.insert_str(
                    line.len() - 1,
                    &format!(r#","select":"{}""#, flea::json::escape(anchor)),
                );
            }
            (line, staged)
        });
        if self.send_listing(&self.listing_request(line, cx)) {
            self.browse.in_flight += 1;
        }
        self.selection_reset();
        self.validate_marks(false);
        self.browse.refresh = Some(Refresh {
            query: self.find.owner.query().to_owned(),
            visible_cursor,
            anchor_name,
            anchor_row: None,
            listing: staged,
            stamp: None,
            rows: RefreshRows::AwaitingListing,
            cursor_row: None,
            resolved: None,
            visible_rows: BTreeMap::new(),
            tagged: false,
            viewport,
            dirty: false,
            moved: None,
            activation: None,
        });
        self.browse.route.pasted = false;
        if let Some(anchor) = anchor {
            self.browse.route.leaf = anchor;
            self.browse.route.leaf_parent = path;
            self.browse.route.leaf_index = -1;
            self.browse.route.select_only = true;
        }
        self.sync_facts(cx);
    }

    pub(super) fn finish_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(refresh) = &mut self.browse.refresh else {
            return;
        };
        let failed = refresh.listing.failed();
        let drawn = refresh
            .stamp
            .and_then(|stamp| self.find.owner.ahead_drawn(stamp));
        if !failed
            && (refresh.rows != RefreshRows::Ready
                || !self.browse.route.leaf.is_empty()
                || self.find.holds_query() && drawn.is_none()
                || self.browse.listing.read(cx).awaiting_switch_layout())
        {
            return;
        }
        let held = refresh.listing.held();
        let shown = drawn.map(Drawn::rows);
        let query = self.find.owner.query();
        let view = self.browse.listing.read(cx);
        let cursor::ResolvedCursor {
            cursor,
            rank,
            layout,
            ..
        } = refresh.resolve_cursor(self.listing.cursor, drawn, held.total, query, view);
        let window_row = held.row(cursor);
        let row = window_row.or_else(|| {
            refresh
                .cursor_row
                .as_ref()
                .filter(|(index, _)| *index == cursor)
                .map(|(_, row)| row)
        });
        let landed = row.map(|row| row.name.as_str());
        let same_row = refresh.same_row(landed, shown, rank, held.total);
        let offset = match refresh.viewport {
            Viewport::Anchor {
                offset,
                scroll,
                mode,
            } if same_row
                && refresh.moved.is_none()
                && view.scroll_y() == scroll
                && view.view_mode() == mode
                && refresh.query == self.find.owner.query() =>
            {
                Some(offset)
            }
            _ => None,
        };
        let revision = view.scroll_revision();
        let reveal = view.reveal_pending()
            || refresh
                .viewport
                .reveals(revision, same_row, shown, cursor, query);
        let (scroll, visible) = layout.drawn(view.scroll_y(), rank.unwrap_or(0), offset, reveal);
        let count = view.window_size();
        if !failed {
            let offscreen = !reveal && offset.is_none() && row.is_some();
            let needed_cursor = (!offscreen
                && refresh
                    .cursor_row
                    .as_ref()
                    .is_none_or(|(index, _)| *index != cursor))
            .then_some(cursor);
            if let Some(window::Request {
                start,
                count,
                missing,
            }) = window::required_window(
                &held,
                shown,
                needed_cursor,
                visible,
                count,
                &mut refresh.visible_rows,
            ) {
                if let Some(row) = window_row {
                    refresh.cursor_row = Some((cursor, row.clone()));
                }
                if let Some(line) = refresh.listing.window_request(start, count) {
                    refresh.rows = RefreshRows::AwaitingWindow(missing);
                    if !self.send_listing(&self.listing_request(line, cx)) {
                        self.listing_failed(cx);
                    }
                }
                return;
            }
        }

        let activate = match &refresh.activation {
            Some(Activation::Named {
                name,
                query: target,
                ..
            }) => landed == Some(name.as_str()) && target == query,
            Some(Activation::Row(matches)) => {
                same_row && refresh.query == query && matches.is_none_or(|m| m.fits(drawn, cursor))
            }
            None => false,
        };
        if let Some(FindReturn::Refresh(matches)) = self.find.enter_after
            && !matches.fits(drawn, cursor)
        {
            self.find.enter_after = None;
        }
        if !refresh.visible_rows.is_empty() && !failed {
            if !refresh.visible_rows.contains_key(&cursor) {
                refresh.cursor_row = row.map(|row| (cursor, row.clone()));
            }
            let rows = std::mem::take(&mut refresh.visible_rows)
                .into_values()
                .collect();
            refresh.listing.hold_visible_rows(rows);
        }
        if failed {
            self.cancel_refresh_return();
            self.browse.route.leaf.clear();
            self.browse.route.select_only = false;
        }
        let Some(mut refresh) = self.browse.refresh.take() else {
            return;
        };
        if refresh.moved.is_some() {
            self.browse.refresh_target = if same_row && !failed {
                RefreshTarget::Ready
            } else {
                RefreshTarget::Missing
            };
        }
        let location = self.listing.location.clone();
        self.browse.focused = refresh.cursor_row.filter(|(row, _)| *row == cursor);
        refresh.listing.move_cursor(cursor);
        self.browse.listing.update(cx, |view, _| {
            view.listing_mut().commit_refresh(refresh.listing);
        });
        if !failed {
            self.browse.numbering = Default::default();
            if let Some(stamp) = refresh.stamp {
                self.find_stamp(stamp, cx);
            }
            self.browse.listing.update(cx, |view, _| {
                view.land_refresh_scroll(scroll, refresh.tagged);
            });
        }
        self.sync_facts(cx);
        if self.find.enter_after.take().is_some() && refresh.activation.is_none() {
            self.find_enter(true, cx);
        }
        if let Some(activation) = refresh.activation
            && activate
            && (activation.is_open() || !self.find.owner.typing())
            && !self.listing_input_blocked()
            && self.refresh_activation_has_focus(&activation, cx)
        {
            match activation {
                Activation::Named { open: true, .. } => self.accept(cx),
                _ => self.activate_row(cursor, cx),
            }
        }
        if self.listing.location == location
            && !self.answered()
            && !self.accept_state().submitting()
        {
            self.refill_viewport(cx);
            if refresh.dirty {
                self.delay_refresh(cx);
            }
        }
    }

    pub(super) fn finish_route_refresh(&mut self, cx: &mut Context<Self>) {
        if self.browse.refresh_after_route
            && !self.browse.route.pending()
            && self.browse.in_flight == 0
        {
            self.browse.refresh_after_route = false;
            self.delay_refresh(cx);
        }
    }

    fn delay_refresh(&mut self, cx: &mut Context<Self>) {
        if self.browse.refresh_delay.is_some() {
            return;
        }
        // Coalesce a burst that raced the scan and leave a ready window for input between scans.
        let location = self.listing.location.clone();
        self.browse.refresh_delay = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let _ = this.update(cx, |picker, cx| {
                picker.browse.refresh_delay = None;
                if picker.listing.location == location
                    && !picker.search.owner.active()
                    && !picker.accept_state().submitting()
                    && !picker.answered()
                {
                    picker.refresh_folder(cx);
                }
            });
        }));
    }

    pub(super) fn refresh_target_missing(&self) -> bool {
        self.browse.refresh_target == RefreshTarget::Missing
    }
}

#[path = "refresh_cursor.rs"]
mod cursor;
#[cfg(test)]
pub(super) use cursor::RESOLUTIONS;
#[path = "refresh_input.rs"]
mod input;
#[path = "refresh_window.rs"]
mod window;
