//! Search reply handling and query-line keyboard dispatch for the file picker.
use super::picker::Picker;
use crate::g2::file_search::StripKey;
use crate::window::input::read_dialog_paste;
use flea::{
    jsondoc::{self, Json},
    protocol::{parse_reply, Reply},
};
use gpui::{Context, KeyDownEvent, Window};

impl Picker {
    pub(super) fn search_line(&mut self, text: &str, cx: &mut Context<Self>) {
        let mut error = None;
        self.search_update(
            None,
            |search, host| {
                if let Err(detail) = search.line(text, host) {
                    error = Some(detail);
                }
            },
            cx,
        );
        if let Some(detail) = error {
            let msg = self
                .locale
                .catalog
                .tr_args("window.backend_protocol", &[&detail]);
            self.say(msg, true, cx);
        }
    }

    pub(super) fn search_listing_line(
        &mut self,
        kind: &str,
        document: &Json,
        text: &str,
        sgen: u64,
        cx: &mut Context<Self>,
    ) {
        if !self.search.owner.session.accepts(sgen) || self.search.owner.session.leaving {
            return;
        }
        match kind {
            "listed" => {
                let path = document
                    .get("path")
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let total = document
                    .get("n")
                    .and_then(jsondoc::Json::as_f64)
                    .map_or(0, |n| n.max(0.) as usize);
                self.search.pending_listed = Some((sgen, path, total));
            }
            "rows" => {
                let Ok(Reply::Rows { start, rows, .. }) = parse_reply(text) else {
                    return;
                };
                let (path, total) = match self.search.pending_listed.take() {
                    Some((gen_id, path, total)) if gen_id == sgen => (path, total),
                    _ => (
                        self.browse.listing.read(cx).listing().row_base().to_owned(),
                        self.browse.listing.read(cx).listing().total(),
                    ),
                };
                let keep_cursor = self.search.rows_gen == sgen;
                let live = self.search.live();
                self.search.owner.session.base = path.clone();
                self.browse.listing.update(cx, |view, cx| {
                    view.apply_search(live.then_some(path), total, start, rows, keep_cursor);
                    cx.notify();
                });
                self.browse.reply_gen = self.browse.listing.read(cx).generation();
                self.search.rows_gen = sgen;
                let now = self.search.now();
                self.search.owner.rows_drawn(sgen, now);
                self.search_refresh(cx);
                self.sync_facts(cx);
                self.refill_grid(cx);
                if self.search.enter_after == Some(sgen) {
                    self.search.enter_after = None;
                    if !self.search.typing() && self.search.live() && self.listing.total > 0 {
                        let cursor = self.listing.cursor;
                        self.activate_row(cursor, cx);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn search_key(
        &mut self,
        event: &KeyDownEvent,
        location_shortcut: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.search.typing() {
            let held = event.keystroke.modifiers;
            if self.find.owner.typing()
                && self.find.entry.marked.is_none()
                && event.keystroke.key == "f"
                && held.control
                && !held.alt
                && !held.shift
            {
                return self.search_action("search", window, cx);
            }
            return false;
        }
        let composing = self.search.owner.entry.borrow().marked.is_some();
        if !composing {
            if location_shortcut {
                // Keep search active in Results mode while the path bar is open so Escape in the path bar never leaves search wedged.
                self.search_commit(cx);
                let path = self.browse.path_view(cx);
                path.update(cx, |view, cx| view.open(window, cx));
                return true;
            }
            let key = event.keystroke.key.as_str();
            let held = event.keystroke.modifiers;
            let no_chord = !(held.control || held.alt || held.platform);
            if no_chord && matches!(key, "up" | "down" | "pageup" | "pagedown") {
                let extend = held.shift && self.selection_permitted();
                if self.browse.listing.read(cx).view_mode() == "grid" {
                    let action = match key {
                        "pageup" => "pageUp",
                        "pagedown" => "pageDown",
                        _ => "",
                    };
                    self.grid_key(action, key, extend, cx);
                } else {
                    let page = self.browse.listing.read(cx).list_visible_rows() as isize;
                    let delta = match key {
                        "up" => -1,
                        "down" => 1,
                        "pageup" => -page,
                        _ => page,
                    };
                    self.shown_step(delta, extend, cx);
                }
                return true;
            }
        }
        let strip_key = StripKey::from_event(event);
        let clipboard = matches!(strip_key, StripKey::Paste)
            .then(|| read_dialog_paste(cx))
            .flatten();
        let plain_enter = !composing
            && matches!(strip_key, StripKey::Enter)
            && crate::window::input::modifiers(event.keystroke.modifiers) == 0;
        self.search_update(clipboard, |search, host| search.key_event(event, host), cx);
        if plain_enter && self.search.live() && !self.search.owner.session.leaving {
            let current_gen = self.search.owner.session.r#gen;
            if self.search.rows_gen == current_gen {
                if self.listing.total > 0 {
                    let cursor = self.listing.cursor;
                    self.activate_row(cursor, cx);
                }
            } else {
                self.search.enter_after = Some(current_gen);
            }
        }
        true
    }
}
