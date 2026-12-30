//! Committed query edits go through the existing filter controller in one transaction.
use super::{find::FindReturn, picker::Picker};
use crate::g2::listing_filter::{
    filter::{Drawn, LineKey},
    keys::{self, Classified},
};
use crate::window::input::read_dialog_paste;
use flea::ui_logic_listing_filter as listing_filter;
use gpui::{ClipboardItem, Context, KeyDownEvent, Window};
use std::cell::RefCell;

impl Picker {
    pub(super) fn find_start(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.toolbar_enabled(super::chrome_view::TOOLBAR_FILTER) {
            return true;
        }
        self.browse.focus_filename = false;
        window.focus(&self.focus, cx);
        if self.search_exit(cx) && self.browse.listing.read(cx).listing().is_pending() {
            self.open_filter_on_landing = true;
            return true;
        }
        self.find_begin(cx);
        true
    }

    pub(super) fn find_begin(&mut self, cx: &mut Context<Self>) {
        self.cancel_refresh_return();
        crate::strips::query_input::reopen(&mut self.find.entry, self.find.owner.query());
        self.find_update(
            |filter, _| {
                filter.start();
                None
            },
            cx,
        );
    }

    pub(super) fn find_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.find.owner.typing() {
            return self.find.owner.up()
                && self.find.owner.asked().is_some()
                && event.keystroke.key == "enter"
                && crate::window::input::modifiers(event.keystroke.modifiers) == 0
                && self.browse.refresh.is_none();
        }
        let stroke = &event.keystroke;
        let name = stroke.key.as_str();
        let was_marked = self.find.entry.marked.is_some();
        if self.find.entry.ime_key(name) {
            self.find_changed(cx);
            return true;
        }
        if self.find.entry.marked.is_some() {
            return false;
        }
        if was_marked {
            self.find_changed(cx);
        }
        let held = stroke.modifiers;
        if self.find.entry.control_move(name, held) {
            self.find_refresh(cx);
            return true;
        }
        if self.find.entry.control_erase(name, held) {
            self.find_changed(cx);
            return true;
        }
        if !held.control && !held.alt && !held.platform {
            if matches!(name, "left" | "right") {
                crate::strips::query_input::move_caret(&mut self.find.entry, name, held.shift);
                self.find_refresh(cx);
                return true;
            }
            if name == "delete" {
                self.find.entry.erase(true);
                self.find_changed(cx);
                return true;
            }
        }
        if (held.control || held.platform)
            && !held.alt
            && !held.shift
            && matches!(name, "c" | "x")
            && let Some(text) = self.find.entry.copyable()
        {
            cx.write_clipboard(
                gpui::ClipboardKind::Standard,
                ClipboardItem::new_string(text.to_owned()),
            );
            if name == "x" {
                self.find.entry.replace(None, "");
                self.find_changed(cx);
            }
            return true;
        }
        let selected = self.find.entry.copyable().is_some();
        let key = match keys::classify_for_entry(
            &self.chrome.preset,
            event,
            window.modifiers(),
            selected,
        ) {
            Classified::Paste => {
                if let Some(text) = read_dialog_paste(cx)
                    && self.find.entry.ime_replace(None, &text)
                {
                    self.find_changed(cx);
                }
                return true;
            }
            Classified::Key(LineKey::Text(_)) => return false,
            Classified::Key(LineKey::Backspace) => {
                self.find.entry.erase(false);
                self.find_changed(cx);
                return true;
            }
            Classified::Key(key) => key,
        };
        let enter = matches!(key, LineKey::Enter);
        let mut consumed = true;
        self.find_update(
            |filter, pane| {
                // The chooser pins nothing: its Escape past a filter cancels the dialog.
                if matches!(key, LineKey::Accept) {
                    filter.commit(pane);
                    return None;
                }
                let (took, asked) = filter.line_key(key, pane);
                consumed = took;
                asked
            },
            cx,
        );
        if enter {
            if self.browse.refresh.is_none()
                && let Some(asked) = self.find.owner.asked()
            {
                self.find.enter_after = Some(FindReturn::Answer(asked.id));
            } else {
                self.find_enter(false, cx);
            }
        }
        consumed || self.parity_key(event, window, cx)
    }

    pub(super) fn find_action(&mut self, action: &str, cx: &mut Context<Self>) -> bool {
        if self
            .find
            .stamp
            .and_then(|stamp| self.find.owner.drawn(stamp))
            .is_none()
        {
            return false;
        }
        if action == "selectAll" {
            self.find_update(
                |filter, pane| {
                    filter.select_all(pane);
                    None
                },
                cx,
            );
            return true;
        }
        if !keys::MOVES.contains(&action) {
            return false;
        }
        let view = self.browse.listing.read(cx);
        let page = (view.list_visible_rows() / 2).max(1) as isize;
        let down = action == "cursorDown";
        let step = if view.view_mode() == "grid" {
            let shown = view.shown().map_or(
                crate::grid::Shown::All(self.listing.total),
                crate::grid::Shown::Only,
            );
            let arrow = if down {
                crate::grid::Arrow::Down
            } else {
                crate::grid::Arrow::Up
            };
            shown.view_of(self.listing.cursor).map_or(0, |at| {
                crate::grid::arrow(
                    view.grid_view().layout(shown).columns,
                    Some(at),
                    shown.total(),
                    arrow,
                )
                .map_or(0, |next| next as isize - at as isize)
            })
        } else if down {
            1
        } else {
            -1
        };
        let shown = view.shown();
        let total = self.listing.total;
        let cursor = self.listing.cursor;
        let target = match action {
            "pageDown" => listing_filter::step(shown, total, cursor, page),
            "pageUp" => listing_filter::step(shown, total, cursor, -page),
            "cursorDown" | "cursorUp" => listing_filter::step(shown, total, cursor, step),
            "cursorFirst" => listing_filter::cursor_at_view(shown, total, 0),
            _ => listing_filter::cursor_at_view(shown, total, isize::MAX),
        };
        self.end_range();
        if let Some((row, _)) = target {
            self.move_cursor_with_end(row, action == "cursorLast", cx);
        }
        true
    }

    pub(super) fn refresh_query_drawn(&self) -> bool {
        let owner = &self.find.owner;
        !self.find.holds_query()
            || self
                .find
                .stamp
                .and_then(|stamp| owner.drawn(stamp))
                .is_some_and(|drawn| drawn.query == owner.query())
    }

    pub(super) fn defer_refresh_filter_return(&mut self) -> bool {
        if self.refresh_query_drawn() {
            return false;
        }
        let owner = &self.find.owner;
        let pending = self
            .find_refresh_stamp()
            .and_then(|stamp| owner.ahead_drawn(stamp))
            .map(|drawn| FindReturn::Refresh(MatchReturn::pending(drawn)))
            .or_else(|| owner.asked().map(|asked| FindReturn::Answer(asked.id)));
        self.cancel_refresh_return();
        self.find.enter_after = pending;
        true
    }

    pub(super) fn find_enter(&mut self, replay: bool, cx: &mut Context<Self>) {
        if replay && !self.listing_has_focus(cx) {
            return;
        }
        let ready = self
            .find
            .stamp
            .and_then(|stamp| self.find.owner.drawn(stamp))
            .is_some();
        if self.browse.refresh.is_some() && !self.find.owner.typing() {
            self.activate_cursor(cx);
            return;
        }
        if !ready
            || !self.find.owner.up()
            || self.find.owner.typing()
            || self.listing_input_blocked()
            || self.refresh_target_missing()
        {
            return;
        }
        let cursor = self.listing.cursor;
        let view = self.browse.listing.read(cx);
        if !flea::ui_logic_listing_filter::cursor_shown(view.shown(), Some(cursor)) {
            return;
        }
        if self
            .focused_or_held(cursor, &view.listing().held())
            .is_some()
        {
            self.find.enter_window = None;
            self.activate_row(cursor, cx);
        } else if let Some(stamp) = self.find.stamp {
            self.find.enter_window = Some((stamp, cursor));
        }
    }

    pub(super) fn listing_has_focus(&self, cx: &mut Context<Self>) -> bool {
        self.browse.window.is_some_and(|window| {
            window
                .update(cx, |_, window, _| self.focus.is_focused(window))
                .unwrap_or(false)
        })
    }

    pub(super) fn find_window_landed(&mut self, cx: &mut Context<Self>) {
        if self.take_current_find_window(cx) {
            self.find_enter(false, cx);
        }
    }

    pub(super) fn take_current_find_window(&mut self, cx: &mut Context<Self>) -> bool {
        self.find
            .enter_window
            .take()
            .is_some_and(|(stamp, cursor)| {
                self.find.stamp == Some(stamp)
                    && self.listing.cursor == cursor
                    && self.listing_has_focus(cx)
            })
    }

    pub(super) fn drawn_match_return(&self) -> Option<MatchReturn> {
        let drawn = self.find.owner.drawn(self.find.stamp?)?;
        if drawn.query != self.find.owner.query() {
            return None;
        }
        let rank = flea::ui_logic_listing_filter::view_of(Some(drawn.rows()), self.listing.cursor)?;
        Some(MatchReturn {
            exact: !drawn.narrowed.exact.is_empty(),
            position: Some((rank, drawn.rows().len())),
        })
    }

    pub(super) fn find_changed(&mut self, cx: &mut Context<Self>) {
        if self.find.entry.marked.is_some() {
            self.find_refresh(cx);
            cx.notify();
            return;
        }
        let text = self.find.entry.text.clone();
        if self.find.owner.query() == text {
            self.find_refresh(cx);
            cx.notify();
            return;
        }
        self.cancel_refresh_return();
        self.refresh_query_edited(cx);
        self.find_update(|filter, pane| filter.replace_query(text, pane), cx);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MatchReturn {
    exact: bool,
    // The rank and number of matches in the answer drawn when Return was pressed.
    position: Option<(usize, usize)>,
}

impl MatchReturn {
    fn pending(drawn: &Drawn) -> Self {
        Self {
            exact: !drawn.narrowed.exact.is_empty(),
            position: None,
        }
    }

    pub(super) fn fits(self, drawn: Option<&Drawn>, cursor: usize) -> bool {
        drawn.is_some_and(|drawn| {
            let exact = !drawn.narrowed.exact.is_empty();
            (!self.exact || exact)
                && self.position.is_none_or(|(rank, count)| {
                    exact == self.exact
                        && drawn.rows().len() == count
                        && drawn.rows().get(rank) == Some(&cursor)
                })
        })
    }
}

impl super::text::EntryHost for Picker {
    fn entry(&self) -> &crate::path::entry::Entry {
        &self.find.entry
    }
    fn entry_mut(&mut self) -> &mut crate::path::entry::Entry {
        &mut self.find.entry
    }
    fn drawn(&self) -> &RefCell<super::text::Drawn> {
        &self.find.drawn
    }
    fn focus(&self) -> &gpui::FocusHandle {
        &self.focus
    }
    fn active(&self, window: &Window, _: &gpui::App) -> bool {
        !self.answered()
            && self.find.owner.typing()
            && self.find.entry.editing
            && self.focus.is_focused(window)
    }
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.find_changed(cx);
    }
}
