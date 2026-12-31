//! Plugin section headings: single-line tracked titles with narrow-pane wrapping and unclipped switch stacking.
use super::{AnyRow, PluginsPane};
use crate::controls::even_px;
use crate::g2::plugin_settings::mark::{
    heading, heading_wrapped, metrics as m, tracked, wrapped_tracked,
};
use crate::g2::settings_pages::marks::inherited_mark;
use gpui::{div, prelude::*, px, Context, Div, SharedString};

impl PluginsPane {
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
        let stacked = self.stacked_headings.contains(&index);
        let inner_w = self.last_inner_w.max(1.);
        // The focus band wraps the title and its control evenly; the space above it and the rule sit outside.
        let band = self.scale().of(m::HEADING_BOTTOM);
        // The switch sets a taller content line than the title alone.
        let padding = if switch.is_some() { band - 2. } else { band };
        let top = self.scale().of(if first {
            m::FIRST_HEADING_TOP
        } else {
            m::HEADING_TOP
        });
        let title = if stacked {
            heading_wrapped(
                label,
                &self.probe,
                id,
                self.scale(),
                language,
                self.heading_space_w,
                inner_w,
            )
        } else {
            heading(label, &self.probe, id, self.scale(), language)
        };
        let mut row = self
            .probe
            .attach(div(), format!("band:{id}"))
            .relative()
            .id(("st2-head", index))
            .flex()
            .when(stacked && (switch.is_some() || action.is_some()), |row| {
                row.flex_col().gap(self.px(4.))
            })
            .when(
                !(stacked && (switch.is_some() || action.is_some())),
                |row| row.items_center(),
            )
            .px(self.px(m::PAD_X))
            .py(px(padding))
            .line_height(gpui::relative(1.2))
            .text_size(self.input_typeface.caption)
            .text_color(t.muted)
            .child(title);
        if !stacked {
            row = row.child(div().flex_1());
        }
        if let Some(on) = switch {
            let word = self.page.catalog().tr(if on {
                "plugins.switch.on"
            } else {
                "plugins.switch.off"
            });
            let spacing = self.scale().line(m::TRACKING);
            let switch_el = if stacked {
                let switch_w = (even_px(self.scale().of(m::BOX)) * 1.6).round();
                let word_max = (inner_w - switch_w - self.scale().of(m::GAP)).max(1.);
                let word_el = div().flex_1().min_w_0().child(wrapped_tracked(
                    &word,
                    language,
                    spacing,
                    self.caption_space_w,
                    word_max,
                ));
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(self.px(m::GAP))
                    .child(word_el)
                    .child(self.switch(on, index))
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap(self.px(m::GAP))
                    .child(tracked(&word, language, spacing))
                    .child(self.switch(on, index))
            };
            #[cfg(test)]
            let switch_el = {
                let probe = self.probe.clone();
                switch_el.on_children_prepainted(move |children, _, _| {
                    if let Some(bounds) = children.last() {
                        probe.record(&format!("switch:{index}"), *bounds);
                    }
                })
            };
            row = super::toggle_target(row, label, on, true, cursor).child(switch_el);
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
            let slot = self.heading_action_slot(id, action, live);
            let slot = if stacked {
                div().w_full().flex().justify_end().child(slot)
            } else {
                slot
            };
            row = crate::accessibility::button(row, action.to_owned(), None, live).child(slot);
        }
        let row = row
            .when(live, |row| row.min_h(px(crate::controls::HIT_MIN)))
            .mt(px((top - band).max(0.)));
        outer.child(self.interactive(row, index, cursor, live, cx))
    }

    fn heading_action_slot(&self, id: &str, action: &str, live: bool) -> Div {
        let t = &self.tokens;
        let pin_folder = id == super::super::page::PIN_FOLDER;
        let height = self.px(m::PIN_HEIGHT).max(px(crate::controls::HIT_MIN));
        let [rest, hover, ..] = t.controls.secondary;
        let label_ink =
            |fill| crate::palette::on_ground(t.controls.bright, crate::palette::color(fill), 7.05);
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
        div()
            .flex()
            .items_center()
            .h(if pin_folder { height } else { self.px(14.) })
            .child(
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
            )
    }
}
