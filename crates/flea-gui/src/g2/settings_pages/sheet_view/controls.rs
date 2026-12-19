use super::{Edit, Ink, SheetView, FIELD_H};
use crate::g2::settings_pages::sheet::Filter;
use crate::palette::{color, on_ground};
use flea::keys::{ALT, CONTROL, SHIFT, SUPER};
use gpui::{div, prelude::*, px, Context, Div, FontWeight, SharedString, Stateful, Window};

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

    fn button(&self, id: String, label: String, active: bool, ink: &Ink) -> Stateful<Div> {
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
            .h(px(22.))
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
        if !self.sheet.editable() || self.editing() {
            return None;
        }
        let facts = &self.sheet.bindings.facts;
        let catalog = &self.sheet.catalog;
        let mut buttons = div().flex().flex_none().items_center().gap(px(4.));
        if facts.keys.touches(action) {
            buttons = buttons.child(
                self.button(
                    format!("sheet-reset-{action}"),
                    catalog.tr("keys.edit.reset"),
                    false,
                    ink,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(row) = view.sheet.ranked.get(index) {
                        view.reset(Some(&row.action.clone()), cx);
                    }
                    cx.stop_propagation();
                })),
            );
        }
        if self.sheet.can_bind(action) {
            buttons = buttons.child(
                self.button(
                    format!("sheet-set-{action}"),
                    if self.sheet.rebind_index(action).is_some() {
                        catalog.tr("keys.edit.rebind")
                    } else {
                        catalog.tr("keys.edit.set")
                    },
                    false,
                    ink,
                )
                .border_1()
                .border_color(ink.rule)
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(row) = view.sheet.ranked.get(index) {
                        view.begin(&row.action.clone());
                    }
                    cx.notify();
                    cx.stop_propagation();
                })),
            );
        }
        Some(buttons)
    }

    pub(super) fn controls(&self, window: &Window, ink: &Ink, cx: &Context<Self>) -> Option<Div> {
        self.unit(window)?;
        let sheet = &self.sheet;
        let catalog = &sheet.catalog;
        let count = sheet.bindings.facts.keys.bindings.len();
        let mut line = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .h(px(FIELD_H))
            .flex_none()
            .overflow_hidden();
        if self.editing() {
            return Some(self.banner(line, ink, cx));
        }
        if !self.searching() {
            line = line.child(
                self.button(
                    "sheet-search".into(),
                    catalog.tr("keys.action.search"),
                    false,
                    ink,
                )
                .border_1()
                .border_color(ink.rule)
                .gap(px(8.))
                .h(px(FIELD_H))
                .flex_grow(1.)
                .max_w(px(160.))
                .when(self.card(window).2 >= 720., |button| {
                    button.child(div().text_color(ink.muted).child("Ctrl+F"))
                })
                .on_click(cx.listener(|view, _, window, cx| {
                    window.focus(&view.focus, cx);
                    view.sheet.typing = true;
                    view.sheet.toggle_layer(0);
                    cx.notify();
                })),
            );
        }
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
            line = line.child(
                self.button(format!("sheet-layer-{bit}"), label, active, ink)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.sheet.toggle_layer(bit);
                        cx.notify();
                    })),
            );
        }
        line = line.child(div().flex_1());
        if !sheet.editable() {
            return Some(line);
        }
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
            line = line.child(
                self.button(format!("sheet-filter-{id}"), label, active, ink)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.sheet.bindings.filter = filter;
                        view.sheet.toggle_layer(0);
                        cx.notify();
                    })),
            );
        }
        if count > 0 {
            line = line.child(
                self.button(
                    "sheet-reset-all".into(),
                    catalog.tr("keys.edit.reset_all"),
                    false,
                    ink,
                )
                .on_click(cx.listener(|view, _, _, cx| view.reset(None, cx))),
            );
        }
        Some(line)
    }

    fn banner(&self, line: Div, ink: &Ink, cx: &Context<Self>) -> Div {
        let catalog = &self.sheet.catalog;
        let message = match &self.edit {
            Edit::Recording { action, .. } => {
                catalog.tr_args("keys.edit.record", &[&self.sheet.name_for(action)])
            }
            Edit::Conflict { owner, .. } => catalog.tr_args("keys.edit.conflict", &[owner]),
            Edit::Error(key) => catalog.tr(key),
            Edit::Saving => return line.child("keys.toml..."),
            Edit::Idle => return line,
        };
        let conflict = matches!(self.edit, Edit::Conflict { .. });
        let bg = ink.surface.blend(ink.accent.opacity(0.13));
        line.debug_selector(|| "sheet-recording".into())
            .bg(bg)
            .border_l_2()
            .border_color(ink.accent)
            .px(px(8.))
            .text_color(on_ground(ink.foreground, color(bg), 7.1))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(SharedString::from(message)),
            )
            .when(conflict, |line| {
                line.child(
                    self.button(
                        "sheet-replace".into(),
                        catalog.tr("jobs.button.replace"),
                        true,
                        ink,
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.confirm(cx))),
                )
            })
            .child(
                self.button(
                    "sheet-cancel".into(),
                    catalog.tr("jobs.button.cancel"),
                    false,
                    ink,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.cancel();
                    cx.notify();
                })),
            )
    }
}
