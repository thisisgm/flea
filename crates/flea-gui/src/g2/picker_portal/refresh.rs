//! A watch refresh keeps the chooser on its current folder and resolves its cursor by name.
use super::Picker;
use crate::{
    g2::{
        listing_filter::filter::Drawn,
        picker_listing::{Facts, Listing},
    },
    list::pane::Held,
};
use flea::{protocol::RowFacts, ui_logic_listing_filter as filter};
use gpui::Context;
use std::time::Duration;

#[derive(Default, PartialEq, Eq)]
pub(super) enum RefreshTarget {
    #[default]
    Ready,
    Missing,
}

pub(super) struct Refresh {
    query: String,
    visible_cursor: Option<usize>,
    anchor_name: Option<String>,
    pub(super) anchor_row: Option<usize>,
    pub(super) listing: Listing,
    pub(super) stamp: Option<usize>,
    pub(super) has_rows: bool,
    window: Option<(usize, usize)>,
    cursor_row: Option<(usize, RowFacts)>,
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
    Filter(u64),
    Clear(u64),
}

enum CursorMove {
    Named(String),
    Position { previous: Option<String> },
    End { previous: Option<String> },
}

enum Activation {
    Row,
    Named {
        name: String,
        query: String,
        open: bool,
    },
}

impl Picker {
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
        let view = self.browse.listing.read(cx);
        let visible_cursor = view
            .shown()
            .and_then(|rows| filter::view_of(Some(rows), self.listing.cursor));
        let viewport = if !self.refresh_query_drawn() {
            Viewport::Filter(self.find.edit_scroll_revision)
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
        self.find.enter_window = None;
        self.browse.refresh = Some(Refresh {
            query: self.find.owner.query().to_owned(),
            visible_cursor,
            anchor_name,
            anchor_row: None,
            listing: staged,
            stamp: None,
            has_rows: false,
            window: None,
            cursor_row: None,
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
        let Some(refresh) = &self.browse.refresh else {
            return;
        };
        let failed = refresh.listing.failed();
        let drawn = refresh
            .stamp
            .and_then(|stamp| self.find.owner.ahead_drawn(stamp));
        if !failed
            && (!refresh.has_rows
                || !self.browse.route.leaf.is_empty()
                || self.find.holds_query() && drawn.is_none())
        {
            return;
        }
        let held = refresh.listing.held();
        let shown = drawn.map(Drawn::rows);
        let query = self.find.owner.query();
        let cursor = refresh.cursor(self.listing.cursor, drawn, held.total, query);
        let row = held.row(cursor).or_else(|| {
            refresh
                .cursor_row
                .as_ref()
                .filter(|(index, _)| *index == cursor)
                .map(|(_, row)| row)
        });
        let landed = row.map(|row| row.name.as_str());
        let focused = self
            .browse
            .focused
            .as_ref()
            .map(|(_, row)| row.name.as_str());
        let same_row = refresh.same_row(focused, landed, shown, cursor, held.total);
        let view = self.browse.listing.read(cx);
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
        let reveal = match refresh.viewport {
            Viewport::Move(at) => at == revision && same_row,
            Viewport::Filter(at) => at == revision && !same_row && shown.is_some(),
            Viewport::Clear(at) => at == revision && !self.find.holds_query(),
            _ => false,
        };
        let (scroll, visible) =
            view.refreshed_viewport(&held, shown, cursor, offset, reveal, refresh.tagged);
        let count = view.window_size();
        if !failed {
            // An off-screen focus can be farther away than one backend window can hold.
            let offscreen = same_row && !reveal && refresh.moved.is_none() && offset.is_none();
            let visible = if same_row || reveal { visible } else { 0..0 };
            let required_cursor = (!offscreen).then_some(cursor);
            if let Some(start) = cursor::window_start(&held, shown, required_cursor, visible, count)
            {
                let saved = row.filter(|_| offscreen).map(|row| (cursor, row.clone()));
                let refresh = self.browse.refresh.as_mut().unwrap();
                refresh.cursor_row = saved;
                if refresh.window != Some((start, count)) {
                    refresh.window = Some((start, count));
                    if let Some(line) = refresh.listing.window_request(start, count) {
                        self.send_listing(&self.listing_request(line, cx));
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
            _ => same_row && refresh.query == query,
        };
        if failed {
            self.cancel_refresh_return();
            self.browse.route.leaf.clear();
            self.browse.route.select_only = false;
        }
        let mut refresh = self.browse.refresh.take().unwrap();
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
            if let Some(line) = self.browse.listing.read(cx).list_window_request() {
                self.send_listing(&self.listing_request(line, cx));
            }
            self.refill_grid(cx);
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

    pub(super) fn refresh_facts(&mut self, facts: &mut Facts, cx: &gpui::App) {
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

    pub(super) fn focused_or_held<'a>(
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

#[path = "refresh_cursor.rs"]
mod cursor;
#[path = "refresh_input.rs"]
mod input;
