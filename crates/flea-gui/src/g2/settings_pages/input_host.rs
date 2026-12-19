//! Only actual editable hosts participate in platform text input.
use super::input::{input_handler, type_key, Editor, Field, Host, KeyUse};
use super::{
    geometry::{self as g, Scale},
    marks::mark,
    seams::{Ink, Request},
};
use super::{SettingsView, SheetView};
use crate::list::Typeface;
use gpui::{div, prelude::*, px, Context, Div, FocusHandle, KeyDownEvent, Window};

const CLEAR_HIT_W: f32 = 30.;

// Name the existing search clear hit target, which already paints its own mark.
pub(super) fn clear_button<T: Host>(
    control: gpui::Stateful<Div>,
    host: &T,
    cx: &Context<T>,
    clear: fn(&mut T, &mut Context<T>),
) -> gpui::Stateful<Div> {
    let label = host.input_catalog().tr("jobs.button.dismiss");
    let enabled = can_clear(host);
    crate::accessibility::button(control, label, None, enabled)
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .w(px(CLEAR_HIT_W))
        .cursor(gpui::CursorStyle::Arrow)
        .when(enabled, |button| {
            button.on_click(cx.listener(move |view, _, _, cx| {
                if can_clear(view) {
                    clear(view, cx);
                }
                cx.stop_propagation();
            }))
        })
}

fn can_clear(host: &impl Host) -> bool {
    !host.editor().retired
        && host
            .draft()
            .is_some_and(|query| !query.is_empty() || !host.editor().entry.text.is_empty())
}

impl Host for SettingsView {
    fn editor(&self) -> &Editor {
        &self.editor
    }
    fn editor_mut(&mut self) -> &mut Editor {
        &mut self.editor
    }
    fn draft(&self) -> Option<&str> {
        self.panel.query.as_deref()
    }
    fn input_focus(&self, _: &Window) -> &FocusHandle {
        &self.focus
    }
    fn input_catalog(&self) -> &std::sync::Arc<flea::i18n::I18n> {
        &self.panel.catalog
    }
    fn edited(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.editor.publish() {
            self.panel.query_changed(text);
        }
        cx.notify();
    }
}
input_handler!(SettingsView);

impl SettingsView {
    pub(crate) fn takes_text(&self, window: &Window) -> bool {
        self.live_input(window)
    }

    pub(super) fn query_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.panel.query.is_none() {
            return false;
        }
        if !self.editor.retired && !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        self.sync_editor();
        if self.text_menu_key(event, window, cx) {
            return true;
        }
        match self.editor.key(event, cx) {
            KeyUse::Text if !type_key(self, event, window, cx) => return true,
            KeyUse::Text => {}
            KeyUse::Handled => self.edited(cx),
            KeyUse::Command => {
                self.panel
                    .key(&event.keystroke.key, "", event.keystroke.modifiers.shift);
                self.flush(cx);
            }
        }
        cx.stop_propagation();
        true
    }
}

impl Host for SheetView {
    fn editor(&self) -> &Editor {
        &self.editor
    }
    fn editor_mut(&mut self) -> &mut Editor {
        &mut self.editor
    }
    fn draft(&self) -> Option<&str> {
        Some(&self.sheet.query)
    }
    fn input_focus(&self, _: &Window) -> &FocusHandle {
        &self.focus
    }
    fn input_catalog(&self) -> &std::sync::Arc<flea::i18n::I18n> {
        &self.sheet.catalog
    }
    fn edited(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.editor.publish() {
            self.sheet.query_changed(text);
        }
        cx.notify();
    }
    // Over a keyboard keys look themselves up until Ctrl+F opens the search, so neither a dead key nor an input method
    // composes into the field before then.
    fn accepts_input(&self, window: &Window) -> bool {
        let sheet = &self.sheet;
        let resting = sheet.keyboard.is_some() && !sheet.typing && sheet.query.is_empty();
        let editor = &self.editor;
        !self.editing()
            && !resting
            && !editor.retired
            && self.focus.is_focused(window)
            && editor.drawn.borrow().line.accepts(&editor.entry)
    }
}
input_handler!(SheetView);

impl SettingsView {
    /// The search field the sheet uses: magnifier, the typed text and caret, and the clear mark at its end.
    pub(super) fn field<T: Host + gpui::EntityInputHandler>(
        view: gpui::Entity<T>,
        ink: &Ink,
        corner: f32,
        typeface: &Typeface,
        s: Scale,
    ) -> Div {
        let focus_view = view.downgrade();
        div()
            .h(px(s.of(g::FIELD_H)))
            .flex()
            .items_center()
            .gap(px(s.of(8.)))
            .px(px(s.of(g::GAP)))
            .border_1()
            .border_color(ink.accent_frame)
            .rounded(px(corner))
            .bg(ink.background)
            .text_size(typeface.body)
            .text_color(ink.foreground)
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                let _ = focus_view.update(cx, |view, cx| {
                    if view.draft().is_some() && !view.editor().retired {
                        window.focus(view.input_focus(window), cx);
                        cx.notify();
                    }
                });
            })
            .child(mark("search", s.of(14.), ink.muted))
            .child(Field::mount(view, typeface, true))
            .child(mark("x", s.of(12.), ink.muted))
    }
}

impl SheetView {
    pub(crate) fn takes_text(&self, window: &Window) -> bool {
        self.live_input(window)
    }

    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_editor();
        if self.edit_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.text_menu_key(event, window, cx) {
            return;
        }
        if self.reset_key(event, window, cx) || self.chord_down(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        match self.editor.key(event, cx) {
            KeyUse::Text if !type_key(self, event, window, cx) => return,
            KeyUse::Text => {}
            KeyUse::Handled => self.edited(cx),
            KeyUse::Command => {
                self.sheet.key(&event.keystroke.key, "");
                self.flush(cx);
            }
        }
        cx.stop_propagation();
    }

    pub(super) fn flush(&mut self, cx: &mut Context<Self>) {
        for request in std::mem::take(&mut self.sheet.requests) {
            if request == Request::Close {
                self.editor.retire();
            }
            cx.emit(request);
        }
        cx.notify();
    }
}

impl SettingsView {
    pub(super) fn sync_plugin_input(&self, cx: &mut Context<Self>) {
        if let Some(plugin) = &self.plugins {
            let enabled = !self.editor.retired
                && self.panel.section == "plugins"
                && self.panel.side == super::Side::Pane
                && self.panel.query.is_none();
            plugin.update(cx, |plugin, cx| {
                if plugin.mounted_input_focus(self.focus.clone(), enabled, self.typeface.clone()) {
                    cx.notify();
                }
            });
        }
    }
}
