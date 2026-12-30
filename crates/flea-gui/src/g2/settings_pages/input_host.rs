//! Only actual editable hosts participate in platform text input.
use super::input::{input_handler, type_key, Editor, Field, Host, KeyUse};
use super::{
    geometry::{self as g, Scale},
    marks::{inherited_mark, mark},
    seams::{Ink, Request},
};
use super::{SettingsView, SheetView};
use crate::list::Typeface;
use gpui::{div, prelude::*, px, Context, Div, FocusHandle, KeyDownEvent, Window};

// Keep the clear target on the same editable host as the field.
pub(super) fn clear_button<T: Host>(
    control: gpui::Stateful<Div>,
    host: &T,
    cx: &Context<T>,
    clear: fn(&mut T, &mut Context<T>),
) -> gpui::Stateful<Div> {
    let label = host.input_catalog().tr("jobs.button.dismiss");
    let enabled = can_clear(host);
    crate::accessibility::button(control, label, None, enabled)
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
        self.panel
            .query
            .as_deref()
            .or_else(|| self.panel.tag_draft())
    }
    fn draft_id(&self) -> usize {
        if self.panel.query.is_some() {
            1
        } else if let Some(edit) = &self.panel.tag_edit {
            2 + edit.index
        } else {
            0
        }
    }
    fn input_focus(&self, _: &Window) -> &FocusHandle {
        &self.focus
    }
    fn field_shows_focus(&self, window: &Window) -> bool {
        window.is_window_active()
    }
    fn input_catalog(&self) -> &std::sync::Arc<flea::i18n::I18n> {
        &self.panel.catalog
    }
    fn edited(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.editor.publish() {
            if self.panel.query.is_some() {
                self.panel.query_changed(text);
            } else if self.panel.editing_tag() {
                self.panel.tag_draft_changed(text);
            }
        }
        cx.notify();
    }
}
input_handler!(SettingsView);

impl SettingsView {
    pub(crate) fn close_session(&mut self) {
        self.panel.leave_tag_edit();
        self.editor.retire();
        self.sync_editor();
    }

    pub(crate) fn takes_text(&self, window: &Window) -> bool {
        self.live_input(window)
    }

    fn drive_editor_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_command: impl FnOnce(&mut Self, &KeyDownEvent),
    ) -> bool {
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
                on_command(self, event);
                self.flush(cx);
            }
        }
        cx.stop_propagation();
        true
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
        self.drive_editor_key(event, window, cx, |view, event| {
            view.panel
                .key(&event.keystroke.key, "", event.keystroke.modifiers.shift);
        })
    }

    pub(super) fn tag_edit_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.panel.editing_tag() {
            return false;
        }
        self.drive_editor_key(event, window, cx, |view, event| {
            let key = event.keystroke.key.as_str();
            match key {
                "escape" => view.panel.cancel_tag_edit(),
                "enter" | "return" | "kp_enter" => {
                    view.panel.commit_tag_edit();
                }
                "tab" | "backtab" | "up" | "down" => {
                    view.panel.leave_tag_edit();
                    view.panel.key(key, "", event.keystroke.modifiers.shift);
                }
                _ => {}
            }
        })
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
    fn field_shows_focus(&self, window: &Window) -> bool {
        window.is_window_active()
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

fn search_icon(colors: crate::controls::Colors) -> gpui::Hsla {
    crate::palette::on_ground(colors.idle, crate::palette::color(colors.field_focus), 4.6)
}

impl SettingsView {
    /// The search field the sheet uses: magnifier, the typed text and caret, and the clear mark at its end.
    pub(super) fn field<T: Host + gpui::EntityInputHandler>(
        (host, view): (&T, gpui::Entity<T>),
        ink: &Ink,
        corner: f32,
        typeface: &Typeface,
        s: Scale,
        window: &Window,
        (clear, placeholder): (Option<gpui::Stateful<Div>>, Option<&str>),
    ) -> Div {
        let focused = host.input_focus(window).is_focused(window) && window.is_window_active();
        let colors = ink.controls;
        let icon = search_icon(colors);
        let focus_view = view.downgrade();
        let input = Field::mount(view, host, typeface, true, window, placeholder);
        let placeholder = placeholder
            .filter(|_| clear.is_none())
            .map(|label| gpui::SharedString::from(label.to_owned()));
        let clear = clear.map(|button| {
            crate::controls::button_plate(
                button
                    .size(px(s.of(24.).max(crate::controls::HIT_MIN)))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center(),
                corner,
                icon,
                (colors.hover_fill, colors.hover_ink),
            )
            .child(inherited_mark("x", s.of(12.)))
        });
        let field = div()
            .h(px(s.search_height()))
            .flex()
            .items_center()
            .gap(px(s.of(8.)))
            .pl(px(s.of(g::GAP)))
            .pr(px(s.of(3.)))
            .py(px(1.))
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
            .child(mark("search", s.of(14.), icon))
            .map(|field| match placeholder {
                Some(label) => field.child(
                    div()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(
                            div()
                                .debug_selector(|| "palette-placeholder".into())
                                .absolute()
                                .inset_0()
                                .pl(px(3.))
                                .flex()
                                .items_center()
                                .text_color(ink.muted)
                                .child(div().min_w_0().truncate().child(label)),
                        )
                        .child(input),
                ),
                None => field.child(input),
            })
            .children(clear);
        crate::controls::text_field(field, colors, corner, focused)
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
        if self.text_menu_key(event, window, cx) {
            return;
        }
        if self.edit_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.palette_key(event, window, cx)
            || self.reset_key(event, window, cx)
            || self.chord_down(event, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        let key = event.keystroke.key.as_str();
        let in_results = self.results_focus.is_focused(window);
        let composing = self.editor.entry.marked.is_some();
        if !composing && self.searching() && !self.sheet.ranked.is_empty() {
            if self.page_shortcuts(event, window, cx) {
                cx.stop_propagation();
                return;
            }
            if matches!(key, "tab" | "backtab") {
                let next = if in_results {
                    &self.focus
                } else {
                    self.sheet.moved = true;
                    &self.results_focus
                };
                window.focus(next, cx);
                cx.notify();
                cx.stop_propagation();
                return;
            }
            if matches!(key, "up" | "down") && !event.keystroke.modifiers.modified() {
                window.focus(&self.results_focus, cx);
            } else if in_results && !matches!(key, "escape" | "enter" | "return" | "kp_enter") {
                window.focus(&self.focus, cx);
            }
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

#[cfg(test)]
#[test]
fn search_marks_clear_the_text_floor_on_stock_fields() {
    use crate::palette::{color, Theme};
    use flea::{jsondoc, theme::ratio};

    let stock = jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = stock.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(palettes.len(), 23);
    for (name, spec) in palettes {
        let theme = Theme::from_text(spec.as_str().unwrap());
        let colors = crate::controls::Colors::for_theme(theme, theme.background, theme.foreground);
        let rest = ratio(
            color(search_icon(colors)).quantized(),
            color(colors.field_focus).quantized(),
        );
        let hovered = ratio(color(colors.hover_ink), color(colors.hover_fill));
        assert!(rest >= 4.5 && hovered >= 4.5, "{name}: {rest}, {hovered}");
    }
}
