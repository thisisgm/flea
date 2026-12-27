//! Publish result identity, count and first window together.
use super::Picker;
use flea::{
    json::{field_str, field_usize},
    protocol::{parse_reply, Reply},
};
use gpui::Context;

impl Picker {
    pub(super) fn search_reply(&mut self, kind: &str, line: &str, cx: &mut Context<Self>) -> bool {
        let generation = field_usize(line, "gen").map(|query_gen| query_gen as u64);
        match kind {
            "searched" | "searchcoverage" | "contentsmatches" => {
                if generation.is_some_and(|query_gen| self.search.owner.session.accepts(query_gen))
                {
                    self.search_update(
                        None,
                        |search, host| {
                            let _ = search.line(line, host);
                        },
                        cx,
                    );
                    self.search_replay(cx);
                }
            }
            "error" if field_str(line, "where").as_deref() == Some("searchcontents") => {
                if generation.is_some_and(|query_gen| self.search.owner.session.accepts(query_gen))
                {
                    self.search.enter_after = None;
                    self.search.clear_cursor_window();
                    self.search_update(
                        None,
                        |search, host| {
                            search.contents_failed(line, host);
                        },
                        cx,
                    );
                    if let Some(message) = field_str(line, "msg") {
                        self.say(message, true, cx);
                    }
                }
            }
            "listed" if generation.is_some() => {
                if generation.is_some_and(|query_gen| self.search.owner.session.accepts(query_gen))
                    && let Ok(Reply::Listed { total, .. }) = parse_reply(line)
                    && let Some(path) = field_str(line, "path").filter(|path| path.starts_with('/'))
                    && let Some(stamp) = field_usize(line, "listing")
                {
                    self.search.listed = Some((path, total, stamp));
                }
            }
            "rows" => {
                if let Some(query_gen) = generation {
                    if self.search.owner.session.accepts(query_gen) {
                        self.search_rows(query_gen, line, cx);
                    }
                } else if let Some(query_gen) = self.search.landed {
                    self.search_rows(query_gen, line, cx);
                } else {
                    return false;
                }
            }
            "searchopened" | "searchclosed" | "searching" | "searchremap" => {}
            _ => return false,
        }
        true
    }

    fn search_rows(&mut self, query_gen: u64, line: &str, cx: &mut Context<Self>) {
        let Some(stamp) = field_usize(line, "listing") else {
            return;
        };
        let Ok(Reply::Rows { start, rows, .. }) = parse_reply(line) else {
            return;
        };
        let first = field_usize(line, "gen").is_some();
        let listed = self
            .search
            .listed
            .as_ref()
            .is_some_and(|pending| pending.2 == stamp);
        if first
            && listed
            && let Some((path, total, _)) = self.search.listed.take()
        {
            if start.saturating_add(rows.len()) > total {
                return;
            }
            self.search.clear_cursor_window();
            self.selection_reset();
            self.browse.listing.update(cx, |view, _| {
                view.listing_mut()
                    .search_rows(path.clone(), stamp, total, start, rows);
                view.reveal();
            });
            self.search.owner.session.base = path;
            self.search.landed = Some(query_gen);
            self.browse.numbering = Default::default();
            let now = self.search.now();
            self.search.owner.rows_drawn(query_gen, now);
        } else if self.search.landed == Some(query_gen) {
            self.browse.listing.update(cx, |view, _| {
                view.listing_mut().search_window(stamp, start, rows);
            });
        } else {
            return;
        }
        self.sync_facts(cx);
        let held = self.browse.listing.read(cx).listing().held();
        if self.search.cursor_window == Some((held.listing, self.listing.cursor))
            && held.row(self.listing.cursor).is_some()
        {
            self.search.cursor_window = None;
        }
        self.refresh_search_strip(cx);
        self.search_replay(cx);
    }

    pub(super) fn search_target(&self, cx: &gpui::App) -> Option<String> {
        let listing = self.browse.listing.read(cx).listing();
        let _ = listing.search_base()?;
        let held = listing.held();
        let cursor = listing.cursor();
        let row = held.row(cursor)?;
        let directory = flea::ui_logic_picker_listing::directory(row.dir, row.mode, &row.icon);
        (self.search.operable(&held, cursor)
            && directory == flea::ui_logic_picker_portal::folder_mode(&self.req))
        .then(|| listing.row_path(&row.name))
    }

    fn search_replay(&mut self, cx: &mut Context<Self>) {
        if self.search.enter_after.is_none() && self.search.enter_window.is_none() {
            return;
        }
        let session = &self.search.owner.session;
        if session.mode != flea::ui_logic_file_search::Mode::Results || self.listing_input_blocked()
        {
            self.search.enter_after = None;
            self.search.enter_window = None;
            return;
        }
        if let Some(query_gen) = self.search.enter_after
            && (self.search.landed != Some(query_gen) || self.listing.total == 0)
        {
            if session.answered == query_gen && !session.running {
                self.search.enter_after = None;
            }
            return;
        }
        let held = self.browse.listing.read(cx).listing().held();
        let cursor = self.listing.cursor;
        if held.row(cursor).is_none()
            || self
                .search
                .enter_window
                .is_some_and(|target| target != (held.listing, cursor))
        {
            return;
        }
        self.search.enter_after = None;
        self.search.enter_window = None;
        let Some(window) = self.browse.window else {
            return;
        };
        let focused = window
            .update(cx, |_, window, _| self.focus.is_focused(window))
            .unwrap_or(false);
        if focused {
            self.activate_row(cursor, cx);
        }
    }
}
