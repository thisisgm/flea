//! The title's corner: what the keyboard shows held or looked up, the key that opens its search, Escape and the close
//! mark; and the card's hint when the window is too small for the keyboard.
use super::super::{fit, SheetView, TITLE_H};
use super::held;
use crate::controls::HIT_MIN;
use crate::g2::settings_pages::{
    marks::mark,
    seams::{Ink, Request},
};
use flea::ui_logic_settings_pages::sheet_keyboard::held_words;
use gpui::{div, prelude::*, px, Context, Div, SharedString, Window};

impl SheetView {
    /// A key let go in another window sends no key-up here, so losing the window forgets what was held.
    pub(crate) fn forget_on_blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.blur = Some(cx.observe_window_activation(window, |view, window, cx| {
            if !window.is_window_active() {
                view.sheet.forget();
                view.sheet.bindings.over = None;
                cx.notify();
            }
        }));
    }

    /// The title's corner: its hint and the close mark Settings has, which closes the sheet as Escape does.
    pub(in crate::g2::settings_pages::sheet_view) fn corner(
        &self,
        window: &Window,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let palette = self.sheet.is_palette();
        let scale = if palette {
            fit::text_scale(&self.typeface).max(1.)
        } else {
            1.
        };
        let mark_size = 16. * scale;
        div()
            .flex()
            .items_center()
            .gap(px(if palette { 2. } else { 10. }))
            .child(self.corner_hint(window, ink))
            .child({
                let label = self.sheet.catalog.tr("card.close");
                let close = div()
                    .id("sheet-close")
                    .role(gpui::Role::Button)
                    .aria_label(label.clone())
                    .debug_selector(|| "sheet-close".into())
                    .relative()
                    .size(px(if palette { HIT_MIN * scale } else { TITLE_H }))
                    .flex()
                    .items_center()
                    .justify_center();
                crate::controls::tooltip(close, "sheet-close", label)
                    .child(mark("x", mark_size, ink.foreground).when(palette, |icon| {
                        // The SVG's visible stroke ends at about 81% of its view box.
                        icon.ml_auto().mr(px(-(mark_size * 0.19).round()))
                    }))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.sheet.requests.push(Request::Close);
                        view.flush(cx);
                    }))
            })
    }

    /// What the corner reads: the held modifiers or looked-up chord; at rest the key that opens the search; while
    /// searching, in a window too small for the keyboard, and without one, the sheet's own Escape hint.
    fn corner_hint(&self, window: &Window, ink: &Ink) -> Div {
        let sheet = &self.sheet;
        let esc = || SharedString::from(sheet.catalog.tr("card.esc"));
        // Without a drawn keyboard the corner keeps the sheet's own Escape hint.
        let (Some(keyboard), Some(_)) = (sheet.keyboard.as_ref(), self.unit(window)) else {
            return div().child(esc());
        };
        if self.editing() {
            return div().child(esc());
        }
        let hint = div().flex().gap(px(16.));
        if let Some(cap) = sheet
            .bindings
            .over
            .or(sheet.bindings.inspect)
            .filter(|_| sheet.held == 0 && sheet.chord.is_none())
        {
            let label = keyboard
                .bound
                .iter()
                .find(|b| b.cap == cap && b.mask == sheet.layer())
                .map_or_else(
                    || sheet.catalog.tr("keys.edit.unbound"),
                    |b| b.label.clone(),
                );
            return hint
                .child(held::chord_line(&keyboard.chord(sheet.layer(), cap), ink))
                .child(SharedString::from(label));
        }
        match sheet.chord {
            Some(cap) => hint.child(held::chord_line(&keyboard.chord(sheet.held, cap), ink)),
            None if sheet.held != 0 => {
                hint.child(held::chord_line(&held_words(sheet.held).join(" + "), ink))
            }
            None => hint.child(esc()),
        }
    }
}
