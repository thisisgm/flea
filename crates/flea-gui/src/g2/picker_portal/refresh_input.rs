//! Cursor input is applied to the drawn rows and resolved again when the watch refresh lands.
use super::{Activation, CursorMove, Picker, RefreshTarget, Viewport};
use flea::{ui_logic_listing_filter as filter, ui_logic_picker_portal as logic};
use gpui::Context;

impl Picker {
    pub(in super::super) fn move_refresh_cursor(
        &mut self,
        index: usize,
        end: bool,
        cx: &mut Context<Self>,
    ) {
        self.cancel_refresh_return();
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
        if matches!(refresh.viewport, Viewport::RevealAfterClear { .. }) {
            refresh.viewport = Viewport::Stay;
        }
        refresh.visible_cursor = filter::view_of(view.shown(), index);
        refresh.query = self.find.owner.query().to_owned();
        refresh.anchor_row = None;
        refresh.cursor_row = None;
        self.browse.refresh_target = RefreshTarget::Ready;

        let locate = !refresh.listing.is_pending();
        self.place_cursor(index, true, cx);
        if locate {
            self.relocate();
            self.finish_refresh(cx);
        }
    }

    pub(in super::super) fn activate_cursor(&mut self, cx: &mut Context<Self>) {
        if self.refresh_target_missing() {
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
        let refresh = self.browse.refresh.as_mut().unwrap();
        self.find.enter_after = None;
        let Some(name) = name else {
            refresh.activation = refresh.moved.as_ref().map(|_| Activation::Row);
            return;
        };
        let retarget = refresh.anchor_name.as_ref() != Some(&name);
        if retarget {
            self.browse.route.leaf = logic::row_path(&self.listing.location, &name);
            self.browse
                .route
                .leaf_parent
                .clone_from(&self.listing.location);
            self.browse.route.leaf_index = -1;
            self.browse.route.select_only = true;
            refresh.anchor_name = Some(name.clone());
            refresh.anchor_row = None;
            refresh.cursor_row = None;
        }
        refresh.activation = Some(Activation::Named {
            name,
            query: self.find.owner.query().to_owned(),
        });
        if retarget && !refresh.listing.is_pending() {
            self.relocate();
        }
    }

    pub(in super::super) fn can_queue_refresh_open(&self) -> bool {
        !self.backend_unavailable()
            && !self.accept_state().submitting()
            && self.mark_request == 0
            && !logic::saving(&self.req)
            && !logic::folder_mode(&self.req)
            && self.marks.is_empty()
            && !self.refresh_target_missing()
            && !self.listing.failed
            && !self.find.owner.typing()
            && self.browse.refresh.as_ref().is_some_and(|refresh| {
                refresh.moved.is_some() || self.listing.cursor_file.is_some()
            })
    }

    pub(in super::super) fn queue_refresh_open(&mut self) -> bool {
        if self.can_queue_refresh_open()
            && let Some(refresh) = &mut self.browse.refresh
        {
            self.find.enter_after = None;
            refresh.activation = Some(Activation::Open);
            return true;
        }
        false
    }

    pub(in super::super) fn refresh_open_queued(&self) -> bool {
        self.browse
            .refresh
            .as_ref()
            .is_some_and(|refresh| matches!(refresh.activation, Some(Activation::Open)))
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
                        || matches!(activation, Activation::Open)
                            && self.chrome.answer.is_focused(window)
                })
                .unwrap_or(false)
        })
    }

    pub(in super::super) fn cancel_refresh_return(&mut self) {
        self.find.enter_after = None;
        if let Some(refresh) = &mut self.browse.refresh {
            refresh.activation = None;
        }
    }
}
