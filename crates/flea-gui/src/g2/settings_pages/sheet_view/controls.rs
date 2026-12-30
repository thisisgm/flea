use super::super::marks::mark;
use super::{Ink, SheetView};
use crate::controls::{secondary_plate, SegmentMetrics, SegmentedTrack, HIT_MIN};
use crate::g2::settings_pages::sheet::Filter;
use crate::palette::{color, on_ground};
use flea::keys::{ALT, CONTROL, SHIFT, SUPER};
use gpui::{div, prelude::*, px, Context, Div, FontWeight, SharedString, Stateful, Window};

pub(super) const CONTROLS_H: f32 = 60.;
pub(super) const EDIT_GAP: f32 = 4.;

impl SheetView {
    pub(super) fn title_bar(
        &self,
        title: String,
        height: f32,
        palette: bool,
        window: &Window,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .debug_selector(|| "sheet-title".into())
            .h(px(height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(super::STACK_GAP))
            .text_size(px(if palette { height - 4. } else { 16. }))
            .font_weight(FontWeight::BOLD)
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(title)),
            )
            .when(self.sheet.keyboard.is_some(), |line| {
                let label = self.preset_label();
                line.child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .pt(px(
                            (16. - f32::from(self.typeface.caption)).max(0.) * 2. / 3.
                        ))
                        .text_size(self.typeface.caption)
                        .text_color(ink.muted)
                        .child(SharedString::from(label)),
                )
            })
            .child(
                div()
                    .ml_auto()
                    .font_weight(FontWeight::NORMAL)
                    .text_size(self.typeface.caption)
                    .text_color(ink.muted)
                    .child(self.corner(window, ink, cx)),
            )
    }

    pub(super) fn sheet_ink(&self, mut ink: Ink) -> Ink {
        if self.sheet.is_palette() {
            ink.controls.bezel = on_ground(
                ink.controls.bezel,
                color(ink.controls.field).quantized(),
                3.15,
            );
        }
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

    pub(super) fn edit_button(
        &self,
        id: String,
        label: String,
        ink: &Ink,
        primary: bool,
    ) -> Stateful<Div> {
        self.edit_button_named(id, label.clone(), label, ink, primary)
    }

    fn edit_button_named(
        &self,
        id: String,
        label: String,
        aria_label: String,
        ink: &Ink,
        primary: bool,
    ) -> Stateful<Div> {
        let base = control(&id, &aria_label);
        let button = if primary {
            crate::controls::dialog_button(
                base,
                ink.controls,
                self.corner,
                flea::ui_logic_file_ops::card::ButtonState {
                    primary: true,
                    ..Default::default()
                },
            )
        } else {
            secondary_plate(base, ink.controls, self.corner)
        };
        button
            .flex()
            .items_center()
            .h(px(HIT_MIN))
            .px(px(6.))
            .whitespace_nowrap()
            .child(SharedString::from(label))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn edit_buttons(
        &self,
        index: usize,
        action: &str,
        action_label: &str,
        keys: &str,
        ink: &Ink,
        cx: &Context<Self>,
        lifted: bool,
        stacked: bool,
    ) -> Option<Div> {
        if !self.sheet.editable() {
            return None;
        }
        let catalog = &self.sheet.catalog;
        let plain_keys = keys.trim_matches(|ch| matches!(ch, '\u{2066}'..='\u{2069}'));
        let width = self.edit_width;
        let mut buttons = div()
            .flex()
            .flex_none()
            .when(!stacked || self.editing(), |buttons| {
                buttons.w(px(self.reset_width + EDIT_GAP + width))
            })
            .items_center()
            .gap(px(EDIT_GAP));
        // Keep the chord edge fixed even while the banner owns input.
        if self.editing() {
            return Some(buttons);
        }
        if self.sheet.custom_entries(action).next().is_some() {
            let reset = catalog.tr("keys.edit.reset");
            let aria = format!("{reset}: {action_label}");
            buttons = buttons.child(
                self.edit_button_named(format!("sheet-reset-{action}"), reset, aria, ink, false)
                    .w(px(self.reset_width))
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
            let unbound = self.sheet.result_keys(index).is_empty();
            let mut change = *ink;
            if lifted && !unbound {
                let ground = color(ink.surface).quantized();
                for (fill, minimum) in change.controls.secondary.iter_mut().zip([1.25, 1.40, 1.55])
                {
                    *fill = on_ground(*fill, ground, minimum);
                }
            }
            let verb = if unbound {
                catalog.tr("plugins.add.confirm")
            } else {
                catalog.tr("keys.edit.change")
            };
            let aria = if plain_keys.is_empty() {
                format!("{verb}: {action_label}")
            } else {
                format!("{verb}: {action_label}, {plain_keys}")
            };
            buttons = buttons.child(
                self.edit_button_named(format!("sheet-set-{action}"), verb, aria, &change, false)
                    .ml_auto()
                    .w(px(width))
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
        let stack = div().flex().flex_none().min_h(px(CONTROLS_H)).gap(px(8.));
        if self.editing() {
            return Some(self.banner(stack.h(px(CONTROLS_H)).items_center(), ink, cx));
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
                    .when(self.card(window).2 >= 600., |line| {
                        line.child(SharedString::from(catalog.keycap("CTRL + F")))
                    })
                    .on_click(cx.listener(|view, _, window, cx| {
                        window.focus(&view.focus, cx);
                        view.sheet.typing = true;
                        view.sheet.toggle_layer(0);
                        cx.notify();
                    })),
            )
        };
        let stack = stack.flex_col().child(search.flex_none());
        let track = SegmentedTrack {
            colors: ink.controls,
            corner: self.corner,
            metrics: SegmentMetrics::scaled(1.),
        };
        let hover = crate::list::hover_wash::HoverWash::on(cx);
        let mut layers = track.well();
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
                segment(&track, format!("sheet-layer-{bit}"), label, active, hover).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.sheet.toggle_layer(bit);
                        cx.notify();
                    }),
                ),
            );
        }
        let line = div().flex().items_center().gap(px(8.)).child(layers);
        if !sheet.editable() {
            return Some(stack.child(line));
        }
        let mut filters = track.well();
        for (id, label, filter) in [
            ("all", catalog.tr("dialogs.output.all"), Filter::All),
            (
                "custom",
                catalog.tr_args(
                    "keys.edit.custom_count",
                    &[&catalog
                        .locale()
                        .format_count(sheet.bindings.custom_count as i64)],
                ),
                Filter::Custom,
            ),
            ("unbound", catalog.tr("keys.edit.unbound"), Filter::Unbound),
        ] {
            let active = sheet.bindings.filter == filter;
            filters = filters.child(
                segment(&track, format!("sheet-filter-{id}"), label, active, hover).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.sheet.bindings.filter = filter;
                        view.sheet.toggle_layer(0);
                        cx.notify();
                    }),
                ),
            );
        }
        // Each track keeps its measured width, so the filters wrap as a group.
        let mut line = line.flex_wrap().child(filters);
        if count > 0 {
            let label = catalog.tr("keys.edit.reset_all");
            let reset = div()
                .id("sheet-reset-all")
                .debug_selector(|| "sheet-reset-all".into());
            line = line.child(
                crate::accessibility::button(reset, label.clone(), None, true)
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

fn control(id: &str, label: &str) -> Stateful<Div> {
    let id = id.to_owned();
    let node = div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id);
    crate::accessibility::button(node, label.to_owned(), None, true)
}

fn segment(
    track: &SegmentedTrack,
    id: String,
    label: String,
    active: bool,
    hover: bool,
) -> Stateful<Div> {
    track.option(
        crate::accessibility::button(
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id),
            label.clone(),
            Some(active),
            true,
        ),
        SegmentedTrack::label(label.into(), active),
        active,
        true,
        hover,
    )
}
