//! Keyboard and wire routing for the live filter owner.
use super::*;

impl crate::window::pane::PaneHost {
    /// The numbered barrier across a same-folder swap: the ready numbering is asked for once and commits beside its answer.
    pub(crate) fn filter_barrier(&mut self) {
        let owner = &mut self.filter.owner;
        self.pane.swap.filter.standing = !owner.query().is_empty();
        self.pane.swap.filter.settled = owner.ahead_settled();
        let (Some(listing), Some(backend)) =
            (self.pane.filter_owed(self.pane.now()), &self.backend)
        else {
            return;
        };
        let Some(asked) = owner.ask_ahead(listing) else {
            return;
        };
        if backend
            .line(wire::request(asked.id, &asked.query).trim_end().to_owned())
            .is_err()
        {
            owner.refuse_ahead();
            self.pane.swap.filter.settled = owner.ahead_settled();
        }
    }
}

/// The unmodified Enter a waited-on answer or search rows replay once they land.
pub(crate) fn plain_enter() -> KeyDownEvent {
    KeyDownEvent {
        keystroke: gpui::Keystroke {
            key: "enter".into(),
            ..Default::default()
        },
        is_held: false,
        prefer_character_input: false,
    }
}

// Filtered arrows use the same visual neighbours and end policy as an unfiltered Grid.
pub(super) fn vertical_step(host: &crate::window::pane::PaneHost, grid: bool, down: bool) -> isize {
    if !grid {
        return if down { 1 } else { -1 };
    }
    let Some(grid) = host.grid.as_ref() else {
        return 0;
    };
    let shown = host.filter.shown.as_deref().map_or(
        crate::grid::Shown::All(host.pane.held.total),
        crate::grid::Shown::Only,
    );
    let Some(view) = shown.view_of(host.pane.cursor) else {
        return 0;
    };
    let arrow = if down {
        crate::grid::Arrow::Down
    } else {
        crate::grid::Arrow::Up
    };
    crate::grid::arrow(
        grid.view.layout(shown).columns,
        Some(view),
        shown.total(),
        arrow,
    )
    .map_or(0, |next| next as isize - view as isize)
}

impl Shell {
    pub(crate) fn classify_query_key<'a>(
        &self,
        event: &'a KeyDownEvent,
        window: &Window,
        text_selected: bool,
    ) -> Classified<'a> {
        let preset = self
            .launch
            .settings
            .data
            .get("keys")
            .and_then(flea::jsondoc::Json::as_str)
            .unwrap_or("default");
        keys::classify_for_entry(preset, event, window.modifiers(), text_selected)
    }

    pub(crate) fn clipboard_text(&self, cx: &Context<Self>) -> String {
        cx.read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
            .unwrap_or_default()
    }

    /// The query line's keys while it has the caret, and Escape while an unpinned filter stands, ahead of search and marks.
    pub(crate) fn filter_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let side = self.focus_side;
        let Some(host) = &self.panes[side] else {
            return false;
        };
        let owner = &host.filter.owner;
        if !owner.up() || host.search.owner.active() {
            return false;
        }
        if !owner.typing() {
            let plain = crate::window::input::modifiers(event.keystroke.modifiers) == 0;
            if plain
                && event.keystroke.key == "enter"
                && self.focus.is_focused(window)
                && self.keyboard.context == flea::keys::Context::Listing
            {
                return self.filter_enter_held();
            }
            // A pinned filter leaves Escape to the marks, the notice and whatever else the list unwinds.
            if owner.pinned() || !(plain && event.keystroke.key == "escape") {
                return false;
            }
            if event.is_held {
                return true;
            }
            // Focus.js:187: Escape closes the filter and keeps the marks; the list's next Escape clears them.
            self.filter_update(
                side,
                |filter, pane| {
                    filter.escape(pane);
                    None
                },
                cx,
            );
            return true;
        }
        if self.filter_entry_key(event, cx) {
            return true;
        }
        let Some(host) = self.panes[side].as_ref() else {
            return false;
        };
        let owner = &host.filter.owner;
        let text_selected = owner.entry.borrow().copyable().is_some();
        let key = match self.classify_query_key(event, window, text_selected) {
            Classified::Paste => {
                let text = self.clipboard_text(cx);
                self.filter_update(side, |filter, pane| filter.typed(&text, pane), cx);
                return true;
            }
            Classified::Key(key) => key,
        };
        // Enter on the line commits and acts on the highlighted row in the same press; an answer still out acts when it lands.
        let enter = matches!(key, LineKey::Enter) && owner.entry.borrow().marked.is_none();
        let waiting = enter
            .then(|| owner.asked().map(|asked| asked.query.clone()))
            .flatten();
        let mut consumed = true;
        self.filter_update(
            side,
            |filter, pane| {
                let (took, asked) = filter.line_key(key, pane);
                consumed = took;
                asked
            },
            cx,
        );
        if let Some(query) = waiting {
            if let Some(host) = self.panes[side].as_mut() {
                host.filter.enter_after = Some(query);
            }
        } else if enter {
            self.filter_enter_row(event, window, cx);
        }
        consumed
    }

    /// A re-read the answer settled commits beside it; then the row an Enter waited on acts as if Enter came now.
    pub(crate) fn filter_answered(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.panes[side].as_mut() {
            host.filter_barrier();
        }
        self.retick_feedback(side, window, cx);
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        if host.filter.owner.asked().is_some() {
            return;
        }
        let Some(query) = host.filter.enter_after.take() else {
            return;
        };
        if side == self.focus_side
            && host.filter.owner.query() == query
            && self.enter_replay_open(window, cx)
        {
            self.filter_enter_row(&plain_enter(), window, cx);
        }
    }

    /// A waiting Enter acts only while the listing still holds the keyboard; a menu, card or other owner since then drops it.
    pub(crate) fn enter_replay_open(&self, window: &Window, cx: &Context<Self>) -> bool {
        !self.input_blocked(cx)
            && self.rename.edit.is_none()
            && self.focus.is_focused(window)
            && self.keyboard.context == flea::keys::Context::Listing
    }

    // The committed line's Enter, run again through the listing so a file opens in its default app and a folder goes in.
    fn filter_enter_row(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[self.focus_side].as_ref() else {
            return;
        };
        let owner = &host.filter.owner;
        if !owner.up()
            || owner.typing()
            || owner.drawn(host.pane.held.listing).is_none()
            || host.input.shown.view_of(host.pane.cursor).is_none()
            || (host.pane.held.row(host.pane.cursor).is_none()
                && host.input.scroll_cursor != crate::input::ScrollCursor::Keep)
        {
            return;
        }
        self.key(event, window, cx);
    }

    /// A standing filter's Enter waits out a listing or an answer in flight; otherwise the listing's Enter opens the row.
    fn filter_enter_held(&self) -> bool {
        self.panes[self.focus_side].as_ref().is_some_and(|host| {
            host.pane.busy() || host.stopped || host.filter.owner.asked().is_some()
        })
    }

    /// A `filtered` line for this pane: the answer in force lands whole, a stale one is dropped, a broken one is a protocol error.
    pub(crate) fn filter_line(&mut self, side: usize, line: &str, cx: &mut Context<Self>) -> bool {
        if !line.contains("\"filtered\"") {
            return false;
        }
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return false;
        };
        match wire::read(line, host.filter.owner.oldest()) {
            Ok(Line::Other) => false,
            Ok(Line::Stale) => true,
            Ok(Line::Answer(answer)) => {
                self.filter_update(
                    side,
                    |filter, pane| {
                        let _ = filter.receive(answer, pane);
                        None
                    },
                    cx,
                );
                true
            }
            Err(detail) => {
                host.filter.owner.refuse_ahead();
                host.record_error(
                    crate::backend::Failure {
                        key: "window.backend_protocol",
                        detail,
                    },
                    &self.locale,
                );
                true
            }
        }
    }
}
