//! A watch refresh keeps the chooser on its current folder and resolves its cursor by name.
use super::Picker;
use crate::{g2::picker_listing::Facts, list::pane::Held};
use flea::{protocol::RowFacts, ui_logic_listing_filter as filter};
use gpui::Context;
use std::time::Duration;

pub(super) struct Refresh {
    query: String,
    visible_cursor: Option<usize>,
    pub(super) anchor_missing: bool,
    dirty: bool,
    activation: Activation,
}

#[derive(PartialEq, Eq)]
enum Activation {
    Idle,
    Queued,
    Refused,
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
        let visible_cursor = self
            .browse
            .listing
            .read(cx)
            .shown()
            .and_then(|rows| filter::view_of(Some(rows), self.listing.cursor));
        let path = self.listing.location.clone();
        let anchor = self
            .browse
            .focused
            .as_ref()
            .map(|(_, row)| flea::ui_logic_picker_portal::row_path(&path, &row.name));
        let line = self.browse.listing.update(cx, |view, _| {
            let first = view.window_size();
            let listing = view.listing_mut();
            listing.refresh();
            let mut line = listing.request_line(first);
            if let Some(anchor) = &anchor {
                line.insert_str(
                    line.len() - 1,
                    &format!(r#","select":"{}""#, flea::json::escape(anchor)),
                );
            }
            line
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
            anchor_missing: false,
            dirty: false,
            activation: Activation::Idle,
        });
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
        let view = self.browse.listing.read(cx);
        let listing = view.listing();
        let mut cursor = listing.cursor();
        if !self.listing.failed {
            if listing.is_pending()
                || !self.browse.route.leaf.is_empty()
                || (self.find.holds_query()
                    && self
                        .find
                        .stamp
                        .and_then(|stamp| self.find.owner.drawn(stamp))
                        .is_none())
            {
                return;
            }
            if refresh.anchor_missing
                && let Some(drawn) = self
                    .find
                    .stamp
                    .and_then(|stamp| self.find.owner.drawn(stamp))
                && drawn.query == refresh.query
                && drawn.narrowed.exact.is_empty()
            {
                cursor = refresh.ranked_cursor(drawn.rows()).unwrap_or(cursor);
            }
            let needs_window = listing.total() > 0
                && !view.shown().is_some_and(<[usize]>::is_empty)
                && listing.held().row(cursor).is_none();
            if cursor != listing.cursor() || needs_window {
                self.place_cursor(cursor, false, cx);
            }
            if needs_window {
                return;
            }
        }
        let Some(refresh) = self.browse.refresh.take() else {
            return;
        };
        if self.listing.failed {
            self.browse.route.leaf.clear();
            self.browse.route.select_only = false;
        }
        let location = self.listing.location.clone();
        let focused = self.browse.focused.take();
        self.browse
            .listing
            .update(cx, |view, _| view.clamp_scroll());
        self.sync_facts(cx);
        if refresh.activation == Activation::Queued
            && focused.as_ref().map(|(_, row)| row.name.as_str()) == self.listing.row(cursor)
            && refresh.query == self.find.owner.query()
            && !self.find.owner.typing()
            && !self.listing_input_blocked()
            && self.listing_has_focus(cx)
        {
            self.activate_row(cursor, cx);
        }
        if self.listing.location == location
            && !self.answered()
            && !self.accept_state().submitting()
        {
            if let Some(line) = self.browse.listing.read(cx).list_window_request() {
                self.send_listing(&self.listing_request(line, cx));
            }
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

    pub(super) fn refresh_facts(&mut self, facts: &mut Facts, cx: &gpui::App) {
        if facts.failed || facts.total == 0 && self.browse.refresh.is_none() {
            self.browse.focused = None;
            return;
        }
        if let Some(refresh) = &self.browse.refresh {
            facts.state = "loading";
            let keep_cursor = refresh.activation != Activation::Refused
                && refresh.query == self.find.owner.query();
            facts.cursor_file = if keep_cursor {
                self.listing.cursor_file.clone()
            } else {
                None
            };
            return;
        }
        let view = self.browse.listing.read(cx);
        let held = view.listing().held();
        self.browse.focused = self
            .focused_or_held(facts.cursor, &held)
            .map(|row| (facts.cursor, row.clone()));
        if !self.search.owner.active()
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

    pub(super) fn activate_cursor(&mut self, cx: &mut Context<Self>) {
        if let Some(refresh) = &mut self.browse.refresh {
            if refresh.activation != Activation::Refused && self.browse.focused.is_some() {
                refresh.activation = Activation::Queued;
            }
        } else {
            self.activate_row(self.listing.cursor, cx);
        }
    }

    pub(super) fn refuse_refresh_row_input(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(refresh) = &mut self.browse.refresh else {
            return false;
        };
        // The row numbering can change under the input, so Return cannot use the held cursor.
        refresh.activation = Activation::Refused;
        self.listing.cursor_file = None;
        cx.notify();
        true
    }

    pub(super) fn cancel_refresh_return(&mut self) {
        if let Some(refresh) = &mut self.browse.refresh
            && refresh.activation == Activation::Queued
        {
            refresh.activation = Activation::Idle;
        }
    }

    pub(super) fn refresh_filter_cursor(&self, before: usize, fallback: usize) -> usize {
        let Some(refresh) = &self.browse.refresh else {
            return fallback;
        };
        let Some(drawn) = self
            .find
            .stamp
            .and_then(|stamp| self.find.owner.drawn(stamp))
        else {
            return fallback;
        };
        if drawn.query != refresh.query {
            return fallback;
        }
        let rows = drawn.rows();
        if drawn.narrowed.exact.is_empty() {
            return refresh.ranked_cursor(rows).unwrap_or(fallback);
        }
        let at = rows.partition_point(|&row| row < before);
        rows.get(at.min(rows.len().saturating_sub(1)))
            .copied()
            .unwrap_or(fallback)
    }
}

impl Refresh {
    fn ranked_cursor(&self, rows: &[usize]) -> Option<usize> {
        let at = self.visible_cursor.unwrap_or(0);
        rows.get(at.min(rows.len().saturating_sub(1))).copied()
    }
}
