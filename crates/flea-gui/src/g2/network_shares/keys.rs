//! Modal keyboard dispatch for the network card.
use super::{dialog::Focus, view::NetworkView};
use crate::{
    g2::{
        archive_flash::keys::{key_of, Key},
        device_rail::private_entry,
    },
    window::input::{paste_key, read_dialog_paste},
};
use gpui::{ClipboardItem, Context, KeyDownEvent, Window};

impl NetworkView {
    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.model.opened {
            return;
        }
        if self.clipboard_key(event, cx) {
            return;
        }
        let k = &event.keystroke;
        if self.takes_text(window) {
            if k.is_ime_in_progress() && !matches!(k.key.as_str(), "tab" | "backtab" | "enter") {
                return;
            }
            if !self.ime_active(window) && crate::g2::settings_pages::input::is_plain_text_key(k) {
                if let Some(text) = k.key_char.as_deref() {
                    self.ime_replace(None, text, None, false, cx);
                }
                cx.stop_propagation();
                return;
            }
        }
        if self.input.ime_key(&k.key) {
            self.sync_password_state();
            self.edited(cx);
            self.changed(cx);
            cx.stop_propagation();
            return;
        }

        let plain = !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform;
        if plain && k.key == "space" && self.input.editing && !self.model.busy() {
            return;
        }
        if !(plain
            && matches!(
                k.key.as_str(),
                "escape"
                    | "tab"
                    | "backtab"
                    | "enter"
                    | "space"
                    | "backspace"
                    | "delete"
                    | "left"
                    | "right"
                    | "home"
                    | "end"
                    | "down"
                    | "up"
            ))
        {
            return;
        }
        // A space typed into a text field reaches the input handler as text.
        if k.key == "space"
            && plain
            && (self.input.editing || self.model.focus == Focus::Password)
            && !self.model.committed
            && !self.model.busy()
        {
            return;
        }
        cx.stop_propagation();
        if k.key == "escape" {
            return self.close(cx);
        }
        if self.model.busy() {
            if self.model.connecting
                && self.model.focus == Focus::Cancel
                && !event.is_held
                && matches!(k.key.as_str(), "enter" | "space")
            {
                self.close(cx);
            }
            return;
        }
        if self.model.committed {
            match k.key.as_str() {
                "tab" | "backtab" => {
                    self.model.step(k.modifiers.shift || k.key == "backtab");
                    self.load_input();
                    self.changed(cx);
                }
                "enter" | "space" if matches!(self.model.focus, Focus::Cancel | Focus::Connect) => {
                    self.activate(self.model.focus, cx)
                }
                "enter" => {
                    let effects = self.model.submit();
                    self.effects(effects, cx);
                }
                _ => {}
            }
            return;
        }
        match k.key.as_str() {
            "tab" | "backtab" => {
                self.reveal_held(false, cx);
                self.model.step(k.modifiers.shift || k.key == "backtab");
                self.load_input();
            }
            "enter" => {
                let focus = self.model.focus;
                if matches!(
                    focus,
                    Focus::Protocol(_)
                        | Focus::Eye
                        | Focus::Remember
                        | Focus::Tls
                        | Focus::Discover
                        | Focus::Cancel
                        | Focus::Connect
                ) {
                    self.activate(focus, cx);
                } else {
                    let effects = self.model.submit();
                    self.effects(effects, cx);
                }
            }
            "space" if self.model.focus == Focus::Eye => self.reveal_held(true, cx),
            "space" if !self.input.editing && self.model.focus != Focus::Password => {
                self.activate(self.model.focus, cx)
            }
            "backspace" | "delete" if self.model.focus == Focus::Password => {
                private_entry::erase(&mut self.input, &mut self.model.password, k.key == "delete");
                self.sync_password_state();
            }
            "backspace" | "delete" if self.input.editing => {
                self.input.erase(k.key == "delete");
                self.edited(cx);
            }
            "left" | "right" | "home" | "end" if self.model.focus == Focus::Password => {
                let units = self.input.offset_to_utf16(self.input.cursor());
                let units = match k.key.as_str() {
                    "left" => super::secret_edit::previous(&self.model.password, units),
                    "right" => super::secret_edit::next(&self.model.password, units),
                    "home" => 0,
                    _ => super::secret_edit::units(&self.model.password),
                };
                let at = self.input.offset_from_utf16(units);
                if k.modifiers.shift {
                    self.input.select_to(at);
                } else {
                    self.input.move_to(at);
                }
            }
            "left" | "right" | "home" | "end" if self.input.editing => {
                let at = match k.key.as_str() {
                    "left" => self.input.previous(self.input.cursor()),
                    "right" => self.input.next(self.input.cursor()),
                    "home" => 0,
                    _ => self.input.text.len(),
                };
                if k.modifiers.shift {
                    self.input.select_to(at);
                } else {
                    self.input.move_to(at);
                }
            }
            "left" | "right" if !k.modifiers.shift => {
                if let Focus::Protocol(index) = self.model.focus {
                    let previous = key_of(event)
                        .is_some_and(|key| key.read(window.layout_mirrored()) == Key::Left);
                    self.model.step_protocol(index, previous);
                    self.load_input();
                }
            }
            _ => {}
        }
        self.sync_password_state();
        self.changed(cx);
    }

    fn clipboard_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let stroke = &event.keystroke;
        let key = stroke.key.as_str();
        let held = stroke.modifiers;
        let command = (held.control || held.platform) && !held.alt;
        let paste = paste_key(event);
        if !(paste || command && matches!(key, "a" | "c" | "x")) {
            return false;
        }

        cx.stop_propagation();
        let password = self.model.focus == Focus::Password;
        if self.model.busy()
            || self.model.committed
            || !(self.input.editing || password)
            || self.input.marked.is_some()
            || event.prefer_character_input
        {
            return true;
        }

        if paste {
            if let Some(text) = read_dialog_paste(cx) {
                if password {
                    private_entry::replace(
                        &mut self.input,
                        &mut self.model.password,
                        None,
                        &text,
                        false,
                    );
                    self.sync_password_state();
                    self.changed(cx);
                } else if self.input.ime_replace(None, &text) {
                    self.edited(cx);
                }
            }
        } else if key == "a" {
            self.input.select_all();
            self.sync_password_state();
            self.changed(cx);
        } else if let Some(text) = self.input.copyable().filter(|_| !password) {
            cx.write_clipboard(
                gpui::ClipboardKind::Standard,
                ClipboardItem::new_string(text.to_owned()),
            );
            if key == "x" {
                self.input.replace(None, "");
                self.edited(cx);
            }
        }
        true
    }
}
