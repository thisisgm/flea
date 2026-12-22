//! The Add card's source and a schema Field's Edit card compose text through the shared editor.
use super::{
    page::{Card, FormStop, Key},
    view::PluginsPane,
};
use crate::g2::settings_pages::input::{input_handler, type_key, Editor, Host, KeyUse};
use gpui::{Context, FocusHandle, KeyDownEvent, Window};

impl Host for PluginsPane {
    fn editor(&self) -> &Editor {
        &self.editor
    }
    fn editor_mut(&mut self) -> &mut Editor {
        &mut self.editor
    }
    fn draft(&self) -> Option<&str> {
        if !self.input_enabled {
            return None;
        }
        match self.page.card() {
            Card::Add(card) if !card.busy => Some(&card.text),
            Card::Edit { text, busy, .. } if !busy => Some(text),
            _ => None,
        }
    }
    fn field_owns_input(&self) -> bool {
        self.page.form_focus() == FormStop::Field
    }
    fn field_shows_focus(&self, window: &Window) -> bool {
        window.is_window_active()
    }
    fn focus_field(&mut self) {
        self.page.form_stop = FormStop::Field;
    }
    fn input_focus(&self, window: &Window) -> &FocusHandle {
        if self.focus_handle().is_focused(window) {
            self.focus_handle()
        } else {
            &self.input_focus
        }
    }
    fn input_catalog(&self) -> &std::sync::Arc<flea::i18n::I18n> {
        &self.page.i18n
    }
    fn edited(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.editor.publish() {
            match &mut self.page.card {
                Card::Add(card) => {
                    card.text = text;
                    card.error = None;
                }
                Card::Edit {
                    text: draft, error, ..
                } => {
                    *draft = text;
                    *error = None;
                }
                _ => {}
            }
        }
        cx.notify();
    }
}
input_handler!(PluginsPane);

impl PluginsPane {
    pub(crate) fn source_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.page.card(), Card::Add(_) | Card::Edit { .. }) {
            return false;
        }
        self.sync_editor();
        if self.text_menu_key(event, window, cx) {
            return true;
        }
        if self.field_owns_input() && self.editor.entry.marked.is_some() {
            self.editor.key(event, cx);
            self.edited(cx);
            cx.stop_propagation();
            return true;
        }
        let key = match event.keystroke.key.as_str() {
            "tab" if event.keystroke.modifiers.shift => Some(Key::BackTab),
            "tab" => Some(Key::Tab),
            "enter" => Some(Key::Enter),
            "escape" => Some(Key::Escape),
            "space" if !self.field_owns_input() => Some(Key::Space),
            _ => None,
        };
        if let Some(key) = key {
            self.key(key, cx);
            cx.stop_propagation();
            return true;
        }
        if self.draft().is_none() || !self.field_owns_input() {
            cx.stop_propagation();
            return true;
        }
        match self.editor.key(event, cx) {
            KeyUse::Text if !type_key(self, event, window, cx) => return true,
            KeyUse::Text => {}
            KeyUse::Handled => self.edited(cx),
            KeyUse::Command => {}
        }
        cx.stop_propagation();
        true
    }

    pub(crate) fn mounted_input_focus(
        &mut self,
        focus: FocusHandle,
        enabled: bool,
        typeface: crate::list::Typeface,
    ) -> bool {
        let changed = self.input_focus != focus
            || self.input_enabled != enabled
            || self.input_typeface != typeface;
        self.input_focus = focus;
        self.input_typeface = typeface;
        self.input_enabled = enabled;
        if !enabled && self.menu_shows() {
            self.menu.dismiss();
        }
        self.sync_editor();
        changed
    }
}

impl PluginsPane {
    pub(crate) fn on_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.input_enabled || self.source_key(event, window, cx) {
            return;
        }
        let keystroke = &event.keystroke;
        // An open choice menu keeps every key; Tab walks its options as the window's own menus do.
        if self.menu.row().is_some() {
            let read =
                crate::window::input::reading(keystroke.key.as_str(), window.layout_mirrored());
            let key = match (read, keystroke.modifiers.shift) {
                ("tab", false) => "down",
                ("tab", true) => "up",
                (read, _) if read.chars().count() > 1 => read,
                _ => keystroke.key_char.as_deref().unwrap_or(""),
            };
            cx.stop_propagation();
            return self.menu_key(key, window, cx);
        }
        if keystroke.key == "tab" {
            if matches!(self.page.card(), Card::Remove { .. }) {
                cx.stop_propagation();
                self.key(Key::Tab, cx);
            }
            return;
        }
        let plain = !keystroke.modifiers.control
            && !keystroke.modifiers.alt
            && !keystroke.modifiers.platform;
        let listing = *self.page.card() == Card::None;
        let key =
            match crate::window::input::reading(keystroke.key.as_str(), window.layout_mirrored()) {
                "up" => Key::Up,
                "down" => Key::Down,
                "left" => Key::Left,
                "right" => Key::Right,
                "enter" => Key::Enter,
                "escape" => Key::Escape,
                "backspace" => Key::Backspace,
                "space" if !matches!(self.page.card(), Card::Add(_) | Card::Edit { .. }) => {
                    Key::Space
                }
                _ => match (keystroke.key_char.as_deref(), plain) {
                    // The list walks on j, k, h and l as every other Settings section does.
                    (Some("j"), true) if listing => Key::Down,
                    (Some("k"), true) if listing => Key::Up,
                    (Some("h"), true) if listing => Key::Left,
                    (Some("l"), true) if listing => Key::Right,
                    (Some(text), true) => Key::Text(text.to_string()),
                    _ => return,
                },
            };
        cx.stop_propagation();
        if listing
            && matches!(key, Key::Enter | Key::Space)
            && let Some(at) = self.page.cursor().filter(|&at| self.opens_menu(at))
        {
            return self.open_menu(at, window, cx);
        }
        self.key(key, cx);
    }
}
