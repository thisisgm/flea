//! Cursor input is applied to the drawn rows and resolved again when the watch refresh lands.
use super::super::find::FindReturn;
use super::{cursor::visible_rank, Activation, CursorMove, Picker, RefreshTarget, Viewport};
use flea::{ui_logic_listing_filter as filter, ui_logic_picker_portal as logic};
use gpui::Context;

impl Picker {
    pub(in super::super) fn move_refresh_cursor(
        &mut self,
        index: usize,
        end: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(refresh) = &mut self.browse.refresh else {
            return;
        };
        let view = self.browse.listing.read(cx);
        let listing = view.listing();
        if listing.total() == 0 {
            return;
        }
        let index = index.min(listing.total() - 1);
        let held = listing.held();
        let route = &mut self.browse.route;
        let target = if let Some(row) = held.row(index) {
            route.leaf = logic::row_path(&self.listing.location, &row.name);
            CursorMove::Named(row.name.clone())
        } else {
            // An unheld destination keeps its position or End intent until the new rows land.
            route.leaf.clear();
            let previous = held
                .row(self.listing.cursor)
                .map(|row| &row.name)
                .or(match &refresh.moved {
                    Some(CursorMove::Named(name)) => Some(name),
                    Some(CursorMove::Position { previous } | CursorMove::End { previous }) => {
                        previous.as_ref()
                    }
                    None => None,
                })
                .or_else(|| self.browse.focused.as_ref().map(|(_, row)| &row.name))
                .cloned();
            if end {
                CursorMove::End { previous }
            } else {
                CursorMove::Position { previous }
            }
        };
        route.leaf_parent.clone_from(&self.listing.location);
        route.leaf_index = -1;
        route.select_only = !route.leaf.is_empty();
        refresh.anchor_name = match &target {
            CursorMove::Named(name) => Some(name.clone()),
            _ => None,
        };
        refresh.moved = Some(target);
        refresh.visible_cursor = filter::view_of(view.shown(), index);
        refresh.query = self.find.owner.query().to_owned();
        refresh.anchor_row = None;
        refresh.cursor_row = None;
        refresh.resolved = None;
        self.browse.refresh_target = RefreshTarget::Ready;

        let locate = !refresh.listing.is_pending();
        self.place_cursor(index, true, cx);
        let revision = self.browse.listing.read(cx).scroll_revision();
        let Some(refresh) = &mut self.browse.refresh else {
            return;
        };
        refresh.viewport = Viewport::Move(revision);
        if locate {
            self.relocate();
            self.finish_refresh(cx);
        }
    }

    pub(in super::super) fn activate_cursor(&mut self, cx: &mut Context<Self>) {
        if (self.browse.refresh.is_none() && self.retry_stale_listing(cx))
            || self.refresh_target_missing()
        {
            return;
        }
        if self.browse.refresh.is_none() {
            self.activate_row(self.listing.cursor, cx);
        } else if !self.defer_refresh_filter_return() {
            self.queue_drawn_refresh_return(cx);
        }
    }

    fn queue_drawn_refresh_return(&mut self, cx: &mut Context<Self>) {
        let view = self.browse.listing.read(cx);
        let cursor = self.listing.cursor;
        if !filter::cursor_shown(view.shown(), Some(cursor)) {
            return;
        }
        let held = view.listing().held();
        let name = self
            .focused_or_held(cursor, &held)
            .map(|row| row.name.clone());
        let matches = self.drawn_match_return();
        self.cancel_refresh_return();
        if let Some(name) = name {
            self.queue_named_refresh_activation(name, false);
        } else if let Some(refresh) = &mut self.browse.refresh {
            if refresh.moved.is_some() {
                refresh.activation = Some(Activation::Row(matches));
            } else if let Some(matches) = matches {
                self.find.enter_after = Some(FindReturn::Refresh(matches));
            }
        }
    }

    fn queue_named_refresh_activation(&mut self, name: String, open: bool) {
        self.retarget_refresh_anchor(Some(&name));
        self.find.enter_after = None;
        let Some(refresh) = &mut self.browse.refresh else {
            return;
        };
        refresh.resolved = None;
        refresh.activation = Some(Activation::Named {
            name,
            query: self.find.owner.query().to_owned(),
            open,
        });
    }

    fn retarget_refresh_anchor(&mut self, name: Option<&str>) {
        let Some(refresh) = &mut self.browse.refresh else {
            return;
        };
        if refresh.anchor_name.as_deref() == name {
            return;
        }
        let route = &mut self.browse.route;
        route.leaf = name.map_or_else(String::new, |name| {
            logic::row_path(&self.listing.location, name)
        });
        route.leaf_parent.clone_from(&self.listing.location);
        route.leaf_index = -1;
        route.select_only = name.is_some();
        refresh.anchor_name = name.map(str::to_owned);
        refresh.anchor_row = None;
        refresh.cursor_row = None;
        refresh.resolved = None;
        if !refresh.listing.is_pending() {
            self.relocate();
        }
    }

    pub(in super::super) fn refresh_query_edited(&mut self, cx: &gpui::App) {
        let view = self.browse.listing.read(cx);
        let revision = view.scroll_revision();
        self.find.edit_scroll_revision = revision;
        if let Some(refresh) = &mut self.browse.refresh {
            refresh.resolved = None;
            if !self.find.entry.text.is_empty() {
                refresh.moved = None;
            }
            refresh.viewport = Viewport::Filter {
                revision,
                rank: visible_rank(view),
            };
            self.browse.refresh_target = RefreshTarget::Ready;
        }
    }

    pub(in super::super) fn refresh_filter_visible_rank(&self, cx: &gpui::App) -> Option<usize> {
        match self.browse.refresh.as_ref()?.viewport {
            Viewport::Filter { .. } => visible_rank(self.browse.listing.read(cx)),
            _ => None,
        }
    }

    pub(in super::super) fn refresh_filter_feedback(
        &mut self,
        previous: usize,
        cursor: usize,
        previous_rank: Option<usize>,
        cleared: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(refresh) = &mut self.browse.refresh {
            refresh.resolved = None;
        }
        let view = self.browse.listing.read(cx);
        let rank = view
            .shown()
            .and_then(|rows| filter::view_of(Some(rows), cursor));
        let rank_changed = previous_rank.zip(rank).is_some_and(|(old, new)| old != new);
        if let Some(rank) = rank.filter(|_| self.refresh_query_drawn())
            && let Some(refresh) = &mut self.browse.refresh
        {
            refresh.visible_cursor = Some(rank);
            self.find.owner.query().clone_into(&mut refresh.query);
        }
        if !cleared && cursor == previous && !rank_changed {
            return;
        }
        let reveal = cleared || view.scroll_revision() == self.find.edit_scroll_revision;
        let name = self
            .focused_or_held(cursor, &view.listing().held())
            .map(|row| row.name.clone());
        self.place_cursor(cursor, reveal, cx);
        self.retarget_refresh_anchor(name.as_deref());
        let view = self.browse.listing.read(cx);
        if reveal {
            self.find.edit_scroll_revision = view.scroll_revision();
        }
        let Some(refresh) = &mut self.browse.refresh else {
            return;
        };
        if cleared {
            refresh.visible_cursor = None;
            if !matches!(refresh.moved, Some(CursorMove::Named(_))) {
                refresh.moved = None;
            }
        } else {
            refresh.moved = None;
            self.browse.refresh_target = RefreshTarget::Ready;
        }
        let revision = self.find.edit_scroll_revision;
        refresh.viewport = if cleared {
            Viewport::Clear(revision)
        } else {
            Viewport::Filter {
                revision,
                rank: visible_rank(view),
            }
        };
    }

    pub(in super::super) fn can_queue_refresh_open(&self) -> bool {
        self.browse.refresh.is_some()
            && self.listing.cursor_file.is_some()
            && !self.backend_unavailable()
            && !self.accept_state().submitting()
            && self.mark_request == 0
            && !logic::saving(&self.req)
            && !logic::folder_mode(&self.req)
            && self.marks.is_empty()
            && !self.listing.failed
    }

    pub(in super::super) fn queue_refresh_open(&mut self) -> bool {
        if self.can_queue_refresh_open()
            && let Some(name) = self.listing.cursor_file.clone()
        {
            self.queue_named_refresh_activation(name, true);
            return true;
        }
        false
    }

    pub(in super::super) fn refresh_open_queued(&self) -> bool {
        self.browse
            .refresh
            .as_ref()
            .and_then(|refresh| refresh.activation.as_ref())
            .is_some_and(Activation::is_open)
    }

    pub(super) fn refresh_activation_has_focus(
        &self,
        activation: &Activation,
        cx: &mut Context<Self>,
    ) -> bool {
        self.browse.window.is_some_and(|window| {
            window
                .update(cx, |_, window, _| {
                    self.focus.is_focused(window)
                        || activation.is_open() && self.chrome.answer.is_focused(window)
                })
                .unwrap_or(false)
        })
    }

    pub(in super::super) fn abort_refresh_window(
        &mut self,
        notice: String,
        cx: &mut Context<Self>,
    ) {
        let Some(refresh) = self.browse.refresh.take() else {
            return;
        };
        self.cancel_refresh_return();
        self.find.owner.discard_ahead();
        self.browse.numbering = super::super::browse::Numbering::Stale;
        self.browse.route.leaf.clear();
        self.browse.route.leaf_index = -1;
        self.browse.route.select_only = false;
        self.browse
            .listing
            .update(cx, |view, _| view.listing_mut().abort_refresh(notice));
        self.sync_facts(cx);
        if refresh.dirty {
            self.delay_refresh(cx);
        }
    }

    pub(in super::super) fn cancel_refresh_return(&mut self) {
        self.find.enter_after = None;
        self.find.enter_window = None;
        if let Some(refresh) = &mut self.browse.refresh
            && refresh.activation.take().is_some()
        {
            refresh.resolved = None;
        }
    }
}

impl Activation {
    pub(super) fn is_open(&self) -> bool {
        matches!(self, Self::Named { open: true, .. })
    }
}
