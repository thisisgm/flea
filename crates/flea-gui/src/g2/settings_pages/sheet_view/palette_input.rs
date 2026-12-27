//! Palette keyboard routing and the shared shortcut search field.
use super::{Ink, Request, SettingsView, SheetView};
use crate::g2::settings_pages::geometry::Scale;
use crate::window::input::modifiers as mask;
use flea::keys::{CONTROL, SHIFT};
use gpui::{div, prelude::*, Context, Div, KeyDownEvent, Window};

const PAGE_STEP: i64 = 8;

impl SheetView {
    pub(super) fn sheet_title(&self) -> String {
        let key = if self.sheet.is_palette() {
            "palette.title"
        } else {
            "keys.action.keymapSheet"
        };
        self.sheet.catalog.tr(key)
    }

    /// Handles Command Palette navigation keys before text editing; returns true when consumed.
    pub(in crate::g2::settings_pages) fn palette_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.sheet.is_palette() {
            return false;
        }
        let stroke = &event.keystroke;
        let key = stroke.key.as_str();
        let held = mask(window.modifiers()) | mask(stroke.modifiers);
        let composing = self.editor.entry.marked.is_some();
        if composing {
            return false;
        }
        // Toggle close on Ctrl+Shift+P.
        if held == (CONTROL | SHIFT) && key.eq_ignore_ascii_case("p") {
            if !event.is_held {
                self.sheet.requests.push(Request::Close);
                self.flush(cx);
            }
            return true;
        }
        if key == "escape" {
            self.sheet.requests.push(Request::Close);
            self.flush(cx);
            return true;
        }
        if held == CONTROL && key.eq_ignore_ascii_case("n") {
            self.sheet.step_palette(1);
            cx.notify();
            return true;
        }
        if held == CONTROL && key.eq_ignore_ascii_case("p") {
            self.sheet.step_palette(-1);
            cx.notify();
            return true;
        }
        if (held == 0 || held == SHIFT) && matches!(key, "tab" | "backtab") {
            window.focus(&self.focus, cx);
            cx.notify();
            return true;
        }
        // Use the same modifier policy as the text editor's Enter command.
        let modifiers = stroke.modifiers;
        if matches!(key, "enter" | "return" | "kp_enter")
            && !modifiers.platform
            && (!modifiers.control || modifiers.alt)
        {
            if event.is_held {
                return true;
            }
            if self.reveal_wheel_hidden_selection(window) {
                cx.notify();
            } else if self.sheet.activate_palette() {
                self.flush(cx);
            }
            return true;
        }
        if held == 0 {
            match key {
                "down" => {
                    self.sheet.step_palette(1);
                    cx.notify();
                    return true;
                }
                "up" => {
                    self.sheet.step_palette(-1);
                    cx.notify();
                    return true;
                }
                "pagedown" => {
                    self.sheet.page_palette(PAGE_STEP);
                    cx.notify();
                    return true;
                }
                "pageup" => {
                    self.sheet.page_palette(-PAGE_STEP);
                    cx.notify();
                    return true;
                }
                "backspace" if self.sheet.query.is_empty() => {
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    pub(super) fn search_field(&self, window: &Window, ink: &Ink, cx: &Context<Self>) -> Div {
        self.sheet_search(window, ink, Scale::default(), None, cx)
    }

    pub(super) fn palette_search_field(
        &self,
        window: &Window,
        ink: &Ink,
        scale: Scale,
        cx: &Context<Self>,
    ) -> Div {
        let placeholder = self.sheet.catalog.tr("palette.placeholder");
        self.sheet_search(window, ink, scale, Some(&placeholder), cx)
            .debug_selector(|| "palette-search".into())
    }

    fn sheet_search(
        &self,
        window: &Window,
        ink: &Ink,
        scale: Scale,
        placeholder: Option<&str>,
        cx: &Context<Self>,
    ) -> Div {
        let empty = self.sheet.query.is_empty() && self.editor.entry.text.is_empty();
        let clear = (placeholder.is_none() || !empty).then(|| {
            super::super::input_host::clear_button(
                div()
                    .id("sheet-query-clear")
                    .debug_selector(|| "sheet-query-clear".into()),
                self,
                cx,
                |view, cx| {
                    view.editor.clear();
                    view.sheet.query_changed(String::new());
                    cx.notify();
                },
            )
        });
        SettingsView::field(
            (self, cx.entity()),
            ink,
            self.corner,
            &self.typeface,
            scale,
            window,
            (clear, placeholder),
        )
        .flex_none()
    }
}
