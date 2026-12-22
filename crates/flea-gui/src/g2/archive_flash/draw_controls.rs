//! Archive format and encryption controls share the window's focus recipe.
use super::cards::*;
use super::flash::SEL_FORMAT_LABEL;
use crate::{
    controls::{checkbox, dialog_checkbox_row, SegmentedTrack},
    g2::open_with_properties::shell::glyph,
};
use gpui::{div, prelude::*, Div, Stateful};

impl Draw<'_> {
    pub(super) fn chips(&self, chips: &Chips) -> Div {
        let track = SegmentedTrack {
            colors: self.t.controls,
            corner: self.r,
            metrics: crate::controls::SegmentMetrics::scaled(self.s),
        };
        let enabled = self.press.is_some();
        let mut well = track.well().flex_wrap().max_w_full();
        for (at, label) in chips.options.iter().enumerate() {
            let selected = at == chips.current;
            let target = div()
                .text_size(self.typeface.caption)
                .id(("op2-chip", at))
                .debug_selector(move || format!("op2-chip-{at}"));
            let option = track.option(
                target,
                SegmentedTrack::label(label.clone().into(), selected),
                selected,
                enabled,
                self.hover,
            );
            let option =
                crate::accessibility::button(option, label.clone(), Some(selected), enabled)
                    .when(selected && chips.focused && enabled, |option| {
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
            .w_full()
            .when(!chips.label.is_empty(), |row| {
                row.child(
                    self.label(&chips.label)
                        .debug_selector(|| SEL_FORMAT_LABEL.into()),
                )
            })
            .child(crate::controls::focus_track(
                well,
                self.t.controls,
                self.r,
                self.s,
                chips.focused && enabled,
            ));
        div().child(row)
    }

    pub(super) fn checkline(&self, check: &CheckLine) -> Stateful<Div> {
        let colors = self.t.controls;
        let box_ = checkbox(colors, self.r, self.px(CHECK), check.checked)
            .when(check.checked, |shape| {
                shape.child(glyph(Glyph::Check, CHECK_GLYPH * self.s, colors.on_accent))
            });
        let row = dialog_checkbox_row(div(), colors, self.r, self.s, check.focused)
            .debug_selector(|| "op2-encrypt".into())
            .id("op2-encrypt")
            .when(!check.focused && self.press.is_some(), |row| {
                row.hover(move |row| row.bg(crate::controls::row_wash(colors, false, true)))
            })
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
