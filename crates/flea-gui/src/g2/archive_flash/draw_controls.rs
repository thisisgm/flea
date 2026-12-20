//! Archive format and encryption controls share the window's focus recipe.
use super::cards::*;
use super::flash::SEL_FORMAT_LABEL;
use crate::{
    controls::{checkbox, focus_row, hover_row, SegmentedTrack},
    g2::open_with_properties::shell::glyph,
};
use gpui::{div, prelude::*, px, Div, Stateful};

impl Draw<'_> {
    pub(super) fn chips(&self, chips: &Chips) -> Div {
        let track = SegmentedTrack {
            colors: self.t.controls,
            corner: self.r,
        };
        let mut well = track.well();
        for (at, label) in chips.options.iter().enumerate() {
            let selected = at == chips.current;
            let option = self
                .text(BOARD_BODY)
                .debug_selector(move || format!("op2-chip-{at}"))
                .id(("op2-chip", at))
                .child(label.clone());
            let option = track.option(option, selected, self.press.is_some());
            let option = crate::accessibility::button(option, label.clone(), Some(selected), true)
                .when(selected && chips.focused, |option| {
                    option.aria_active_descendant()
                })
                .when_some(self.press.clone(), |option, press| {
                    option.on_click(move |_, window, cx| press(&Hit::Chip(at), window, cx))
                });
            well = well.child(option);
        }
        let row = div()
            .id("op2-format")
            .flex()
            .flex_col()
            .items_start()
            .pl(px(10.))
            .pr(px(8.))
            .py(px(5.))
            .when(!chips.label.is_empty(), |row| {
                row.child(
                    self.label(&chips.label)
                        .debug_selector(|| SEL_FORMAT_LABEL.into()),
                )
            })
            .child(well);
        let row = focus_row(row, self.t.controls, self.r, chips.focused);
        div().child(hover_row(
            row,
            self.t.controls,
            chips.focused,
            self.press.is_some(),
        ))
    }

    pub(super) fn checkline(&self, check: &CheckLine) -> Stateful<Div> {
        let colors = self.t.controls;
        let box_ = checkbox(colors, self.r, self.px(CHECK), check.checked)
            .when(check.checked, |shape| {
                shape.child(glyph(Glyph::Check, CHECK_GLYPH * self.s, colors.on_accent))
            });
        let row = div()
            .debug_selector(|| "op2-encrypt".into())
            .id("op2-encrypt")
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(10.))
            .pr(px(8.))
            .py(px(5.))
            .child(box_)
            .child(
                self.text(BOARD_BODY)
                    .text_color(if check.focused {
                        colors.bright
                    } else {
                        colors.fg
                    })
                    .child(check.label.clone()),
            );
        let row = focus_row(row, colors, self.r, check.focused);
        let row = hover_row(row, colors, check.focused, self.press.is_some());
        let toggled = if check.checked {
            gpui::accesskit::Toggled::True
        } else {
            gpui::accesskit::Toggled::False
        };
        crate::accessibility::checkbox(row, check.label.clone(), toggled, true)
            .when(check.focused, |row| row.aria_active_descendant())
            .when_some(self.press.clone(), |row, press| {
                row.on_click(move |_, window, cx| press(&Hit::Check, window, cx))
            })
    }
}
