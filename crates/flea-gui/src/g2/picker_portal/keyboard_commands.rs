//! Chooser-wide confirmation and the keyboard handoff between Filename and the listing.
use super::{filename::FieldKey, Picker};
use flea::ui_logic_picker_portal::{self as logic, Check};
use gpui::{Context, KeyDownEvent, Window};

impl Picker {
    fn filter_answer_pending(&self) -> bool {
        let owner = &self.find.owner;
        owner.asked().is_some()
            || (self.find.holds_query()
                && self
                    .find
                    .stamp
                    .and_then(|stamp| owner.drawn(stamp))
                    .is_none())
    }

    pub(super) fn confirm_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let stroke = &event.keystroke;
        let held = stroke.modifiers;
        if event.prefer_character_input || stroke.key != "enter" || held.alt || held.platform {
            return false;
        }
        let confirm = held.control && !held.shift;
        let shift_enter = held.shift && !held.control;
        if !confirm && !shift_enter {
            return false;
        }
        if !self.browse.route.asked.is_empty()
            || !self.browse.route.leaf.is_empty()
            || self.folder_busy()
            || (self.search.owner.active()
                && (!self.search.owner.session.live() || !self.search.current()))
        {
            return true;
        }
        let pick_folder =
            shift_enter && logic::folder_mode(&self.req) && self.focus.is_focused(window);
        if (!confirm && !pick_folder) || self.chrome.menu_view.is_some() || self.composing(cx) {
            return false;
        }
        if let Some(field) = &self.browse.filename
            && field.read(cx).focus.is_focused(window)
            && field.update(cx, |field, cx| field.text_menu_key(event, window, cx))
        {
            return true;
        }
        if self.filter_answer_pending() || self.listing.state == "loading" {
            return true;
        }
        if pick_folder {
            if self.mark_request == 0
                && let Some(path) = self.highlighted_folder(cx)
            {
                self.accept_marks = true;
                self.mark_request = self.check(&Check::Select {
                    paths: &[path],
                    directory: true,
                });
                cx.notify();
            }
        } else if self.chrome.answer.is_focused(window) && self.accept_state().collision_review() {
            self.replace(cx);
        } else {
            self.accept(cx);
        }
        true
    }

    pub(super) fn save_name_key(
        &mut self,
        event: &KeyDownEvent,
        location_shortcut: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(filename) = self.browse.filename.clone() else {
            return false;
        };
        if !filename.read(cx).focus.is_focused(window) {
            return false;
        }
        let result = filename.update(cx, |field, cx| field.menu_or_key(event, window, cx));
        let key = event.keystroke.key.as_str();
        let composing = filename.read(cx).entry.marked.is_some();
        match &result {
            FieldKey::Enter => self.accept(cx),
            FieldKey::Tab => window.focus(&self.focus, cx),
            FieldKey::Ignored
                if matches!(key, "up" | "down")
                    && !composing
                    && !event.prefer_character_input
                    && crate::window::input::modifiers(event.keystroke.modifiers) == 0 =>
            {
                self.browse.focus_filename = false;
                window.focus(&self.focus, cx);
                self.parity_key(event, window, cx);
            }
            FieldKey::Ignored => return composing || (key != "escape" && !location_shortcut),
            FieldKey::Edited(_) | FieldKey::Moved => {}
        }
        cx.stop_propagation();
        true
    }

    pub(super) fn focus_save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(filename) = &self.browse.filename {
            let focus = filename.update(cx, |field, cx| {
                field.select_stem();
                cx.notify();
                field.focus.clone()
            });
            window.focus(&focus, cx);
        }
    }
}
