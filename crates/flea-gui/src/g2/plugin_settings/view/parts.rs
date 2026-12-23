//! Plugin row controls share the Settings text scale and the row's hit geometry.
use super::{AnyRow, Effect, PluginsPane};
use crate::controls::even_px;
use crate::g2::plugin_settings::mark::{checkbox_metrics, heading, metrics as m, tracked, Mark};
use crate::g2::settings_pages::marks::inherited_mark;
use gpui::{div, prelude::*, px, Context, Div, Hsla, SharedString, Stateful};

impl PluginsPane {
    // Keyboard focus wins when the pointer rests on the same row. Focus is a quiet ground and one 2 px edge
    // beside the whole row, a wrapped choice's header and well included; the leading corners stay square.
    pub(super) fn interactive(
        &self,
        row: Stateful<Div>,
        index: usize,
        cursor: bool,
        live: bool,
        cx: &mut Context<Self>,
    ) -> AnyRow {
        if !live {
            return row;
        }
        use flea::ui_logic_plugin_settings::pages::Row;
        let segmented = matches!(self.page.rows().get(index), Some(Row::Choice { values, swatches, .. })
            if self.choice_look(index, values.len(), swatches) == super::super::dropdown::Look::Inline);
        let row = crate::controls::focus_row(row, self.tokens.controls, 0., cursor);
        crate::controls::hover_row(
            row,
            self.tokens.controls,
            cursor,
            !segmented && crate::list::hover_wash::HoverWash::on(cx),
        )
        .on_click(cx.listener(move |pane, _, window, cx| {
            if pane.opens_menu(index) {
                return pane.open_menu(index, window, cx);
            }
            let effect = pane.page.click(index, pane.wire.as_ref());
            pane.after(effect, cx);
        }))
    }

    /// The label column's offset from the rail: the mark column and its gap on a gutter page, else nothing.
    pub(super) fn indent(&self) -> gpui::Pixels {
        let s = self.scale();
        px(if self.page.gutter() {
            s.of(m::SLOT) + s.of(m::GAP)
        } else {
            0.
        })
    }

    pub(super) fn line(&self, index: usize) -> Stateful<Div> {
        let row = self
            .probe
            .attach(div(), format!("row:{}", self.page.rows()[index].id()))
            .relative();
        #[cfg(test)]
        let row = crate::g2::plugin_settings::fact_tests::measure(row, index, self.probe.clone());
        row.id(("st2-row", index))
            .h(px(self.row_height()))
            .flex()
            .items_center()
            .gap(self.px(m::GAP))
            .px(self.px(m::PAD_X))
            .text_size(self.input_typeface.body)
            .whitespace_nowrap()
    }

    pub(super) fn row_height(&self) -> f32 {
        self.scale().row.max(crate::controls::HIT_MIN)
    }

    pub(super) fn control_line(&self, index: usize) -> Stateful<Div> {
        self.line(index).h(px(even_px(self.row_height())))
    }

    pub(super) fn label(&self, text: &str, ink: Hsla) -> Div {
        div()
            .flex_1()
            .min_w(self.input_typeface.body * crate::g2::settings_pages::geometry::LABEL_FLOOR)
            .overflow_hidden()
            .text_ellipsis()
            .text_color(ink)
            .child(SharedString::from(text.to_string()))
    }

    pub(super) fn received_folder_value(&self, path: &str, ink: Hsla) -> Div {
        let clean = crate::row::shown_name(path);
        let Some(slash) = clean.trim_end_matches('/').rfind('/') else {
            return super::row_value(&clean, ink)
                .text_right()
                .text_ellipsis_middle();
        };
        let (parent, leaf) = clean.split_at(slash);
        let parent = super::row_value(parent, ink);
        let leaf = super::row_value(leaf, ink)
            .flex_none()
            .max_w(gpui::relative(1.))
            .text_ellipsis_middle();
        #[cfg(test)]
        let (parent, leaf) = (
            self.probe.attach(parent.relative(), "flux-folder-parent"),
            self.probe.attach(leaf.relative(), "flux-folder-leaf"),
        );
        div().child(crate::locale_geometry::unmirrored(
            div().flex().justify_end().child(parent).child(leaf),
        ))
    }

    pub(super) fn checkbox(&self, on: bool, index: usize) -> Stateful<Div> {
        let colors = self.tokens.controls;
        let (side, tick) = checkbox_metrics(self.scale());
        let live = self.page.stops(index);
        let frame = crate::controls::checkbox_state(colors, self.radius, px(side), on, live);
        #[cfg(test)]
        let frame =
            frame.on_children_prepainted(self.probe.children(format!("checkbox-tick:{index}")));
        frame.id(("st2-box", index)).when(on, |shape| {
            shape.child(Mark::tick(
                if live {
                    colors.on_accent
                } else {
                    colors.segments.ghost_ink
                },
                tick,
            ))
        })
    }

    pub(super) fn switch(&self, on: bool, index: usize) -> Stateful<Div> {
        let height = px(even_px(self.scale().of(m::BOX)));
        let track = crate::controls::switch(self.tokens.controls, self.radius, height, on);
        #[cfg(test)]
        let track =
            track.on_children_prepainted(self.probe.children(format!("switch-thumb:{index}")));
        track.id(("st2-box", index))
    }

    // A page without marks draws no mark column at all, so its labels start on the headings' edge.
    pub(super) fn slot(&self, glyph: &str, size: f32) -> Option<Div> {
        self.mark_slot(Mark::named(
            glyph,
            self.scale().of(size),
            self.tokens.muted_frame,
        ))
    }

    /// The installed list's slot, which no plugin leaves empty.
    pub(super) fn plugin_slot(&self, glyph: &str, path: &str) -> Option<Div> {
        self.mark_slot(self.plugin_mark(
            glyph,
            path,
            self.scale().of(m::MARK),
            self.tokens.muted_frame,
        ))
    }

    /// A plugin's own mark, else the glyph it names, else the Plugins plug once neither can be drawn.
    pub(super) fn plugin_mark(
        &self,
        glyph: &str,
        path: &str,
        size: f32,
        ink: Hsla,
    ) -> Option<Mark> {
        let loading = matches!(self.marks.get(path), Some(None));
        let owned = self
            .marks
            .get(path)
            .cloned()
            .flatten()
            .filter(|data| !data.is_empty())
            .map(|data| Mark::owned(path, data, size, ink));
        owned
            .or_else(|| Mark::named(glyph, size, ink))
            .or_else(|| Mark::named("plug", size, ink).filter(|_| !loading))
    }

    fn mark_slot(&self, mark: Option<Mark>) -> Option<Div> {
        if !self.page.gutter() {
            return None;
        }
        let slot = div()
            .w(self.px(m::SLOT))
            .h(self.px(m::BOX))
            .flex_none()
            .flex()
            .items_center()
            .justify_center();
        Some(slot.children(mark))
    }

    pub(super) fn heading(
        &self,
        label: &str,
        switch: Option<bool>,
        action: Option<&str>,
        index: usize,
        cursor: bool,
        cx: &mut Context<Self>,
    ) -> AnyRow {
        let (t, first) = (&self.tokens, index == 0);
        let id = self.page.rows()[index].id();
        let language = self.page.catalog().language();
        let heading = heading(label, &self.probe, id, self.scale(), language);
        // The focus band wraps the title and its control evenly; the space above it and the rule sit outside.
        let band = self.scale().of(m::HEADING_BOTTOM);
        // The switch sets a taller content line than the title alone.
        let padding = if switch.is_some() { band - 2. } else { band };
        let top = self.scale().of(if first {
            m::FIRST_HEADING_TOP
        } else {
            m::HEADING_TOP
        });
        let mut row = self
            .probe
            .attach(div(), format!("band:{id}"))
            .relative()
            .id(("st2-head", index))
            .flex()
            .items_center()
            .px(self.px(m::PAD_X))
            .py(px(padding))
            .line_height(gpui::relative(1.2))
            .text_size(self.input_typeface.caption)
            .text_color(t.muted)
            .child(heading)
            .child(div().flex_1());
        if let Some(on) = switch {
            let word = self.page.catalog().tr(if on {
                "plugins.switch.on"
            } else {
                "plugins.switch.off"
            });
            let switch = div()
                .flex()
                .items_center()
                .gap(self.px(m::GAP))
                .child(tracked(&word, language, self.scale().line(m::TRACKING)))
                .child(self.switch(on, index));
            #[cfg(test)]
            let switch = {
                let probe = self.probe.clone();
                switch.on_children_prepainted(move |children, _, _| {
                    if let Some(bounds) = children.last() {
                        probe.record(&format!("switch:{index}"), *bounds);
                    }
                })
            };
            row = super::toggle_target(row, label, on, true, cursor).child(switch);
        }
        // The Pinned heading's action greys with the Shelf it pins into.
        let live = self.page.stops(index);
        let outer = self
            .probe
            .attach(div(), format!("row:{id}"))
            .id(("st2-row", index))
            .flex()
            .flex_col()
            .when(!first, |outer| {
                outer
                    .mt(self.px(m::HEADING_GAP))
                    .child(div().h(px(1.)).flex_none().bg(t.rule()))
            });
        if let Some(action) = action {
            let pin_folder = id == super::super::page::PIN_FOLDER;
            let height = self.px(m::PIN_HEIGHT).max(px(crate::controls::HIT_MIN));
            let [rest, hover, ..] = t.controls.secondary;
            let label_ink = |fill| {
                crate::palette::on_ground(t.controls.bright, crate::palette::color(fill), 7.05)
            };
            let base = div().id("st2-heading-action").bg(rest);
            let action_plate = if live {
                crate::controls::button_plate(
                    base,
                    self.radius,
                    label_ink(rest),
                    (hover, label_ink(hover)),
                )
            } else {
                base.rounded(px(crate::controls::control_radius(
                    self.radius,
                    crate::controls::Radius::Standard,
                )))
                .text_color(t.controls.disabled_ink)
            };
            // The taller Add Plugin plate fits within the heading band.
            let slot =
                div()
                    .flex()
                    .items_center()
                    .h(if pin_folder { height } else { self.px(14.) });
            row = crate::accessibility::button(row, action.to_owned(), None, live).child(
                slot.child(
                    action_plate
                        .flex()
                        .items_center()
                        .gap(self.px(m::ACTION_GAP))
                        .h(height)
                        .when(pin_folder, |button| {
                            button
                                .debug_selector(|| "st2-pin-folder".into())
                                .min_w(px(crate::controls::HIT_MIN))
                        })
                        .overflow_hidden()
                        .px(self.px(6.))
                        .child(inherited_mark("plus", self.scale().of(m::ACTION_GLYPH)))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(SharedString::from(action.to_string())),
                        ),
                ),
            );
        }
        let row = row
            .when(live, |row| row.min_h(px(crate::controls::HIT_MIN)))
            .mt(px((top - band).max(0.)));
        outer.child(self.interactive(row, index, cursor, live, cx))
    }

    pub(super) fn chevron(&self) -> Option<Div> {
        let mirrored =
            crate::locale_geometry::Direction::from_locale(self.page.catalog().locale()).is_rtl();
        Mark::trailing_chevron(
            crate::locale_geometry::trailing_chevron(mirrored),
            self.scale().of(m::CHEVRON),
            self.tokens.muted_frame,
        )
    }

    pub(super) fn action_chevron(&self) -> Option<Div> {
        let mirrored =
            crate::locale_geometry::Direction::from_locale(self.page.catalog().locale()).is_rtl();
        Mark::trailing_chevron(
            crate::locale_geometry::trailing_chevron(mirrored),
            self.scale().of(m::CHEVRON),
            self.tokens.muted_frame,
        )
    }

    // A number row's minus or plus: a chip-sized square that moves the value one step, greyed at its end.
    pub(super) fn step_button(
        &self,
        index: usize,
        setting: &str,
        up: bool,
        live: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.tokens;
        let glyph = if up { "plus" } else { "minus" };
        let button = div()
            .id(("st2-step", index * 2 + usize::from(up)))
            .size(self.px(m::CHIP).max(px(crate::controls::HIT_MIN)))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .children(Mark::named(
                glyph,
                self.scale().of(m::ACTION_GLYPH),
                if live { t.fg } else { t.controls.disabled_ink },
            ));
        let button = crate::controls::dialog_button(
            button,
            t.controls,
            self.radius,
            flea::ui_logic_file_ops::card::ButtonState {
                disabled: !live,
                ..Default::default()
            },
        );
        let key = if up {
            "plugins.step.increase"
        } else {
            "plugins.step.decrease"
        };
        let label = self.page.catalog().tr_args(key, &[setting]);
        crate::accessibility::button(button, label, None, live).on_click(cx.listener(
            move |pane, _, _, cx| {
                cx.stop_propagation();
                pane.page.nudge(index, up, pane.wire.as_ref());
                pane.after(Effect::None, cx);
            },
        ))
    }
}
