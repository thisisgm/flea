//! Find's query keys and the result actions that can pass through the typing line.
use crate::{
    g2::file_search::{Search, StripKey},
    state::Shell,
    window::input::{event_input, printable},
};
use flea::keys::{self, Context as KeyContext, Frontend, Match};
use gpui::{Context, KeyDownEvent, Modifiers, Window};

pub(crate) fn leaves_line(
    preset: &str,
    event: &KeyDownEvent,
    held: Modifiers,
    no_text_selection: bool,
) -> bool {
    let input = event_input(event, held);
    let chorded = input.modifiers & (keys::CONTROL | keys::ALT | keys::SUPER) != 0;
    if !chorded && printable(input.text) {
        return false;
    }
    match keys::lookup(preset, KeyContext::Listing, Frontend::Gui, input) {
        Match::Action("copy" | "cut") => chorded && no_text_selection,
        Match::Action(
            "cursorDown" | "cursorUp" | "cursorFirst" | "cursorLast" | "pageDown" | "pageUp"
            | "extendDown" | "extendUp" | "copyPath",
        ) => true,
        _ => false,
    }
}

impl Shell {
    pub(crate) fn query_window_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !event.keystroke.modifiers.control || self.wheel_blocked(cx) {
            return false;
        }
        let Some(host) = &self.panes[self.focus_side] else {
            return false;
        };
        let action = self.window_shortcut(event, window);
        let allowed = if host.search.owner.typing() {
            action == "commandPalette" && host.search.owner.entry.borrow().marked.is_none()
        } else {
            (host.filter.owner.typing() || host.jump.owner.typing())
                && matches!(action, "settings" | "commandPalette")
        };
        allowed && self.settings_action(action, window, cx)
    }

    pub(crate) fn search_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.focus.is_focused(window) {
            return false;
        }
        let side = self.focus_side;
        let Some(host) = &self.panes[side] else {
            return false;
        };
        if !host.search.owner.active() {
            return false;
        }
        let key = StripKey::from_event(event);
        // Once the query is committed, Enter opens the result and o reveals it.
        if !host.search.owner.typing() && !matches!(key, StripKey::Escape) {
            return false;
        }
        // Result shortcuts leave the query open for further typing.
        let name = self
            .launch
            .settings
            .data
            .get("keys")
            .and_then(flea::jsondoc::Json::as_str)
            .unwrap_or("default");
        {
            let entry = host.search.owner.entry.borrow();
            if host.search.owner.typing()
                && entry.marked.is_none()
                && leaves_line(name, event, window.modifiers(), entry.copyable().is_none())
            {
                return false;
            }
        }
        let clipboard = matches!(key, StripKey::Paste)
            .then(|| {
                cx.read_clipboard(gpui::ClipboardKind::Standard)
                    .and_then(|item| item.text())
            })
            .flatten();
        // Enter commits and opens the result now, or waits for the pending rows; Shift+Enter only commits.
        let enter = host.search.owner.typing()
            && matches!(key, StripKey::Enter)
            && crate::window::input::modifiers(event.keystroke.modifiers) == 0
            && host.search.owner.entry.borrow().marked.is_none();
        self.as_user_input(cx, |shell, cx| {
            shell.search_update(
                side,
                clipboard,
                |search, host| search.key_event(event, host),
                window,
                cx,
            )
        });
        // A strip closed before any query lists nothing, so a view switch it put off goes now.
        self.settle_outline_mode(side, window, cx);
        if enter {
            self.search_enter_row(side, event, window, cx);
        }
        true
    }

    pub(crate) fn commit_search_typing(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panes[side]
            .as_ref()
            .is_some_and(|host| host.pane.state.search && host.search.owner.typing())
        {
            self.as_user_input(cx, |shell, cx| {
                shell.search_update(side, None, Search::commit_result_press, window, cx)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::leaves_line;
    use gpui::{KeyDownEvent, Keystroke, Modifiers};

    #[test]
    fn query_text_takes_precedence_over_file_copy_and_cut() {
        for key in ["c", "x"] {
            let mut event = KeyDownEvent {
                keystroke: Keystroke {
                    key: key.into(),
                    key_char: Some(key.into()),
                    modifiers: Modifiers {
                        control: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                is_held: false,
                prefer_character_input: false,
            };
            let chord = event.keystroke.modifiers;
            assert!(leaves_line("default", &event, chord, true));
            assert!(!leaves_line("default", &event, chord, false));
            event.keystroke.modifiers = Modifiers::none();
            assert!(!leaves_line("default", &event, Modifiers::none(), true));
        }
    }
}
