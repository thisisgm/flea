//! Listing and thumbnail answers belong to the picker listing, never the checks child.
use super::{refresh::RefreshRows, Picker};
use flea::{
    jsondoc::{self, Json},
    ui_logic_picker_portal as logic,
};
use gpui::Context;

impl Picker {
    // One whole line from the listing child.
    pub(super) fn listing_line(&mut self, text: &str, cx: &mut Context<Self>) {
        self.browse.replied = true;
        // A line that names no answer cannot be stale, so it fails the folder the window stands on.
        let Ok(document) = jsondoc::parse(text) else {
            return self.fail_listing(crate::g2::picker_listing::Cause::Protocol, cx);
        };
        if self
            .browse
            .listing
            .update(cx, |view, cx| view.picture_line(&document, cx))
        {
            return;
        }
        let request_generation =
            flea::json::field_usize(text, "pickerGen").map(|value| value as u64);
        if let Some(generation) = request_generation
            && generation != self.browse.listing.read(cx).generation()
        {
            return;
        }
        let kind = document
            .get("t")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned();
        if self.search_reply(&kind, text, cx) {
            return;
        }
        match kind.as_str() {
            "changed" | "watchoverflow" => {
                if document.get("path").and_then(Json::as_str)
                    == Some(self.listing.location.as_str())
                    && !self.search.owner.active()
                    && !self.accept_state().submitting()
                    && !self.answered()
                {
                    self.refresh_folder(cx);
                }
                return;
            }
            "jumped" => return self.jump_answer(&document, cx),
            "paths" => return self.selection_paths(&document, cx),
            "error"
                if flea::json::field_str(text, "where").as_deref() == Some("stale")
                    && flea::json::field_str(text, "path").as_deref() == Some("paths") =>
            {
                return self.selection_paths(&document, cx);
            }
            "filtered" => {
                if !self.browse.rows_stale() || self.browse.refresh.is_some() {
                    self.find_line(text, cx);
                }
                return;
            }
            "peeked" => {
                self.peeked(&document, cx);
                return self.finish_route_refresh(cx);
            }
            "located" => {
                self.located(&document, cx);
                self.finish_refresh(cx);
                return self.finish_route_refresh(cx);
            }
            "listed" => self.landing(&document, request_generation, cx),
            "error" if document.get("where").and_then(Json::as_str) == Some("scan") => {
                self.landing(&document, request_generation, cx)
            }
            _ => {}
        }
        if self.browse.refresh.is_some() {
            return self.refresh_reply(&kind, text, request_generation, cx);
        }
        if kind == "rows" && !self.folder_rows_current(text, cx) {
            return;
        }
        let generation = self.browse.reply_gen;
        let route = &self.browse.route;
        let leaf_row = if route.leaf.is_empty() {
            None
        } else {
            usize::try_from(route.leaf_index).ok()
        };
        let (taken, progress) = self.browse.listing.update(cx, |view, _| {
            let previous = (kind == "rows").then(|| view.listing().held());
            let taken = view.receive(generation, text);
            if taken && let Some(previous) = previous {
                if view.shown().is_some() {
                    return (true, view.retain_filtered_window(&previous));
                }
                if let Some(progress) = view.reconcile_cleared_window(previous, leaf_row) {
                    return (progress, progress);
                }
            }
            (taken, false)
        });
        self.sync_facts(cx);
        if taken && kind == "listed" {
            let stamp = flea::json::field_usize(text, "listing");
            self.navigation_landed();
            self.relocate();
            self.find.stamp = stamp;
        }
        if taken {
            if let Some(stamp) = (kind == "rows")
                .then(|| flea::json::field_usize(text, "listing"))
                .flatten()
            {
                self.find_stamp(stamp, cx);
                if std::mem::take(&mut self.open_filter_on_landing) {
                    self.find_begin(cx);
                }
            }
            self.take_leaf(cx);
            if kind == "rows" {
                self.find_window_landed(cx);
                if progress {
                    self.refill_viewport(cx);
                } else if self.browse.listing.read(cx).shown().is_none() {
                    self.refill_grid(cx);
                }
            }
        }
        self.finish_route_refresh(cx);
    }

    // A listed or scan answer closes one request; it is current only when it answers the newest for the drawn folder.
    fn landing(&mut self, document: &Json, generation: Option<u64>, cx: &mut Context<Self>) {
        self.browse.in_flight = self.browse.in_flight.saturating_sub(1);
        let view = self.browse.listing.read(cx);
        // Recent's listing stands on the base "/" its paths are named under.
        let listed = if logic::is_recent(&self.listing.location) {
            "/"
        } else {
            self.listing.location.as_str()
        };
        let pending = self.browse.refresh.as_ref().map_or_else(
            || view.listing().is_pending(),
            |refresh| refresh.listing.is_pending(),
        );
        let current = pending
            && (generation == Some(view.generation())
                || (generation.is_none() && self.browse.in_flight == 0))
            && document.get("path").and_then(Json::as_str) == Some(listed);
        self.browse.reply_gen = if current { view.generation() } else { 0 };
        if current && generation.is_some() {
            self.browse.in_flight = 0;
        }
    }

    fn refresh_reply(
        &mut self,
        kind: &str,
        text: &str,
        generation: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let Some(refresh) = &mut self.browse.refresh else {
            return;
        };
        let stamp = flea::json::field_usize(text, "listing");
        if kind == "rows"
            && refresh
                .stamp
                .is_some_and(|current| stamp.is_some_and(|stamp| stamp != current))
        {
            return;
        }
        if matches!(refresh.rows, RefreshRows::AwaitingWindow(_))
            && kind == "error"
            && generation == Some(refresh.listing.generation())
            && flea::json::field_str(text, "where").as_deref() == Some("window")
        {
            let notice = flea::json::field_str(text, "msg").unwrap_or_default();
            return self.abort_refresh_window(notice, cx);
        }
        if !refresh.listing.receive(self.browse.reply_gen, text) {
            if kind == "rows" && matches!(refresh.rows, RefreshRows::AwaitingWindow(_)) {
                self.abort_refresh_window(String::new(), cx);
            }
            return;
        }
        match kind {
            "listed" => {
                refresh.stamp = stamp;
                self.relocate();
                self.find_ask_refresh();
            }
            "rows" => {
                if let RefreshRows::AwaitingWindow(missing) = &refresh.rows {
                    let held = refresh.listing.held();
                    if !missing.iter().any(|&index| held.row(index).is_some()) {
                        return self.abort_refresh_window(String::new(), cx);
                    }
                }
                refresh.rows = RefreshRows::Ready;
                refresh.tagged |= refresh
                    .listing
                    .held()
                    .rows
                    .iter()
                    .any(|row| row.tags.is_some());
                if refresh.stamp.is_none() {
                    refresh.stamp = stamp;
                    self.find_ask_refresh();
                }
            }
            _ => {}
        }
        self.finish_refresh(cx);
    }

    fn folder_rows_current(&self, text: &str, cx: &Context<Self>) -> bool {
        if self.browse.rows_stale() || self.browse.listing.read(cx).listing().is_pending() {
            return false;
        }
        let incoming = flea::json::field_usize(text, "listing");
        self.find
            .stamp
            .is_none_or(|stamp| incoming.is_none_or(|incoming| incoming == stamp))
    }

    // The listing child left: rows already drawn stay, and the footer says which failure it was.
    pub(super) fn listing_failed(&mut self, cx: &mut Context<Self>) {
        let cause = if self.browse.replied {
            crate::g2::picker_listing::Cause::Gone
        } else {
            crate::g2::picker_listing::Cause::Unstarted
        };
        self.fail_listing(cause, cx);
    }

    pub(super) fn fail_listing(
        &mut self,
        cause: crate::g2::picker_listing::Cause,
        cx: &mut Context<Self>,
    ) {
        if let Some(refresh) = &mut self.browse.refresh {
            refresh.listing.fail(refresh.listing.generation(), cause);
            self.browse.in_flight = 0;
            self.finish_refresh(cx);
            return;
        }
        self.browse.listing.update(cx, |view, _| {
            let generation = view.generation();
            view.fail(generation, cause)
        });
        self.sync_facts(cx);
    }

    pub(super) fn sync_facts(&mut self, cx: &mut Context<Self>) {
        let view = self.browse.listing.read(cx);
        let (mut facts, shown) = (view.facts(), view.shown().map(<[usize]>::len));
        let search_target = self.search_target(cx);
        let moved = facts.location != self.listing.location;
        self.refresh_facts(&mut facts, cx);
        let listing = &mut self.listing;
        listing.shown_total = shown.unwrap_or(facts.total);
        listing.location = facts.location;
        listing.total = facts.total;
        listing.held = facts.first;
        listing.names = facts.names;
        listing.indices = facts.indices;
        listing.cursor = facts.cursor;
        listing.state = facts.state;
        listing.failed = facts.failed;
        listing.cursor_file = facts.cursor_file;
        listing.search_target = search_target;
        if self.listing.failed {
            self.navigation_failed();
        }
        if moved {
            if self.chrome.folder.is_some() {
                self.end_new_folder(cx);
            }
            self.sync_path(cx);
            if let Some(filename) = &self.browse.filename {
                let folder = self.listing.location.clone();
                filename.update(cx, |field, cx| {
                    if let Some(save) = &field.save {
                        save.update(cx, |save, _| save.field().set_folder(&folder));
                    }
                });
            }
            if logic::saving(&self.req) {
                self.invalidate_save(cx);
            }
        } else if logic::saving(&self.req)
            && matches!(self.listing.state, "ready" | "empty")
            && self.review.is_none()
            && self.save_error.is_empty()
        {
            // The start folder lands without a move, so the supplied name is probed here, even with no rows (#428).
            self.probe_save();
        }
        cx.notify();
    }
}
