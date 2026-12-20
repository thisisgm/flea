use super::super::marks::mark;
use super::{Ink, SheetView};
use crate::g2::settings_pages::sheet::Filter;
use crate::palette::{color, on_ground};
use flea::keys::{ALT, CONTROL, SHIFT, SUPER};
use gpui::{div, prelude::*, px, Context, Div, FontWeight, SharedString, Stateful, Window};

pub(super) const CONTROLS_H: f32 = 56.;

impl SheetView {
    pub(super) fn sheet_ink(&self, mut ink: Ink) -> Ink {
        if self.sheet.keyboard.is_some() {
            ink.surface.a = 1.;
            let bg = color(ink.surface).quantized();
            ink.foreground = on_ground(ink.foreground, bg, 7.1);
            ink.muted = on_ground(ink.muted, bg, 5.6);
            // Leave enough luminance range for an opaque label on a mid-tone accent.
            ink.accent = on_ground(ink.accent, bg, 3.15);
            let fill = color(ink.accent).quantized();
            if (0.17..0.19).contains(&fill.luminance()) {
                ink.accent = on_ground(ink.accent, bg, 4.8);
            }
            ink.rule = on_ground(ink.surface.blend(ink.foreground.opacity(0.28)), bg, 1.9);
        }
        ink
    }

    pub(super) fn button(
        &self,
        id: String,
        label: String,
        active: bool,
        ink: &Ink,
    ) -> Stateful<Div> {
        let selected = if active {
            on_ground(ink.surface, color(ink.accent).quantized(), 4.7)
        } else {
            ink.foreground
        };
        let control = div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id);
        crate::accessibility::button(control, label.clone(), None, true)
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .h(px(24.))
            .px(px(6.))
            .rounded(px(self.corner / 2.))
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis()
            .when(active, |b| {
                b.bg(ink.accent)
                    .text_color(selected)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!active, |b| {
                b.text_color(ink.foreground).hover(|s| s.bg(ink.hover))
            })
            .child(SharedString::from(label))
    }

    pub(super) fn edit_buttons(
        &self,
        index: usize,
        action: &str,
        ink: &Ink,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if !self.sheet.editable() {
            return None;
        }
        let facts = &self.sheet.bindings.facts;
        let catalog = &self.sheet.catalog;
        let width = self.edit_width;
        let gap = 4.;
        let mut buttons = div()
            .flex()
            .flex_none()
            .w(px(self.reset_width + gap + width))
            .items_center()
            .gap(px(gap));
        // Keep the chord edge fixed even while the banner owns input.
        if self.editing() {
            return Some(buttons);
        }
        if facts.keys.touches(action) {
            buttons = buttons.child(
                self.button(
                    format!("sheet-reset-{action}"),
                    catalog.tr("keys.edit.reset"),
                    false,
                    ink,
                )
                .border_1()
                .border_color(ink.accent)
                .w(px(self.reset_width))
                .h(px(22.))
                .on_click(cx.listener({
                    // The row this button was drawn for, wherever a requery has moved it since.
                    let action = action.to_owned();
                    move |view, _, _, cx| {
                        view.reset(Some(&action), cx);
                        cx.stop_propagation();
                    }
                })),
            );
        }
        if self.sheet.can_bind(action) {
            buttons = buttons.child(
                self.button(
                    format!("sheet-set-{action}"),
                    if self.sheet.result_keys(index).is_empty() {
                        catalog.tr("plugins.add.confirm")
                    } else {
                        catalog.tr("keys.edit.change")
                    },
                    false,
                    ink,
                )
                .ml_auto()
                .w(px(width))
                .h(px(22.))
                .border_1()
                .border_color(ink.surface)
                .text_color(ink.muted)
                .when(
                    (self.sheet.chosen() && self.sheet.cursor == index)
                        || self.sheet.hover == Some(super::Hover::Result(index)),
                    |button| button.border_color(ink.accent).text_color(ink.foreground),
                )
                .on_click(cx.listener({
                    let action = action.to_owned();
                    move |view, _, _, cx| {
                        view.begin(&action);
                        cx.notify();
                        cx.stop_propagation();
                    }
                })),
            );
        }
        Some(buttons)
    }

    pub(super) fn controls(&self, window: &Window, ink: &Ink, cx: &Context<Self>) -> Option<Div> {
        let sheet = &self.sheet;
        sheet.keyboard.as_ref()?;
        let catalog = &sheet.catalog;
        let count = sheet.bindings.facts.keys.bindings.len();
        let stack = div().flex().flex_none().h(px(CONTROLS_H)).gap(px(8.));
        if self.editing() {
            return Some(self.banner(stack.items_center(), ink, cx));
        }
        let search = if self.searching() {
            self.search_field(window, ink, cx)
                .h(px(24.))
                .rounded(px(self.corner / 2.))
        } else {
            let label = catalog.tr("keys.edit.find");
            let button = div()
                .id("sheet-search")
                .debug_selector(|| "sheet-search".into());
            div().child(
                crate::accessibility::button(button, label.clone(), None, true)
                    .flex()
                    .items_center()
                    .h(px(24.))
                    .gap(px(8.))
                    .px(px(8.))
                    .cursor_text()
                    .border_1()
                    .border_color(ink.rule)
                    .rounded(px(self.corner / 2.))
                    .text_color(ink.muted)
                    .hover(|s| s.border_color(ink.muted_frame))
                    .child(mark("search", 14., ink.muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(SharedString::from(label)),
                    )
                    .when(self.card(window).2 >= 600., |line| line.child("CTRL + F"))
                    .on_click(cx.listener(|view, _, window, cx| {
                        window.focus(&view.focus, cx);
                        view.sheet.typing = true;
                        view.sheet.toggle_layer(0);
                        cx.notify();
                    })),
            )
        };
        let stack = stack.flex_col().child(search.flex_none());
        let track = || {
            div()
                .flex()
                .items_center()
                .h(px(24.))
                .rounded(px(self.corner / 2.))
                .border_1()
                .border_color(ink.rule)
                .bg(ink.hover)
        };
        let mut layers = track();
        for (bit, label) in [
            (0, catalog.tr("keys.edit.base")),
            (SHIFT, "Shift".into()),
            (CONTROL, "Ctrl".into()),
            (ALT, "Alt".into()),
            (SUPER, "Super".into()),
        ] {
            let active = if bit == 0 {
                sheet.layer() == 0
            } else {
                sheet.layer() & bit != 0
            };
            layers = layers.child(
                self.button(format!("sheet-layer-{bit}"), label, active, ink)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.sheet.toggle_layer(bit);
                        cx.notify();
                    })),
            );
        }
        let line = div().flex().items_center().gap(px(8.)).child(layers);
        if !sheet.editable() {
            return Some(stack.child(line));
        }
        let mut filters = track();
        for (id, label, filter) in [
            ("all", catalog.tr("dialogs.output.all"), Filter::All),
            (
                "custom",
                format!("{} {count}", catalog.tr("keys.edit.custom")),
                Filter::Custom,
            ),
            ("unbound", catalog.tr("keys.edit.unbound"), Filter::Unbound),
        ] {
            let active = sheet.bindings.filter == filter;
            filters = filters.child(
                self.button(format!("sheet-filter-{id}"), label, active, ink)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.sheet.bindings.filter = filter;
                        view.sheet.toggle_layer(0);
                        cx.notify();
                    })),
            );
        }
        let mut line = line.child(filters);
        if count > 0 {
            let label = catalog.tr("keys.edit.reset_all");
            let reset = div()
                .id("sheet-reset-all")
                .debug_selector(|| "sheet-reset-all".into());
            line = line.child(
                crate::accessibility::button(reset, label.clone(), None, true)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .h(px(24.))
                    .ml_auto()
                    .pl(px(6.))
                    .whitespace_nowrap()
                    .child(SharedString::from(label))
                    .text_color(ink.muted)
                    .hover(|s| s.text_color(ink.error))
                    .on_click(cx.listener(|view, _, _, cx| view.reset(None, cx))),
            );
        }
        Some(stack.child(line))
    }
}
