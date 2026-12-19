use super::{Edit, Ink, SheetView};
use crate::palette::{color, on_ground};
use gpui::{div, prelude::*, px, Context, Div, FontWeight, SharedString};

pub(super) fn banner_ink(ink: &Ink, warning: bool) -> Ink {
    let accent = if warning { ink.error } else { ink.accent };
    let surface = ink.surface.blend(accent.opacity(0.20));
    let ground = color(surface).quantized();
    Ink {
        surface,
        accent,
        foreground: on_ground(ink.foreground, ground, 7.1),
        rule: on_ground(surface, ground, 2.7),
        ..*ink
    }
}

impl SheetView {
    fn preset_name(&self) -> String {
        self.sheet.catalog.tr(match self.sheet.preset.as_str() {
            "mac" => "settings.choice.preset_mac",
            "vim" => "settings.choice.preset_vim",
            "windows" => "settings.choice.preset_windows",
            _ => "settings.choice.preset_default",
        })
    }

    pub(super) fn preset_label(&self) -> String {
        let count = self.sheet.bindings.facts.keys.bindings.len();
        if count == 0 {
            return self.preset_name();
        }
        self.sheet.catalog.tr_args(
            "keys.edit.preset",
            &[&self.preset_name(), &count.to_string()],
        )
    }

    pub(super) fn banner(&self, line: Div, ink: &Ink, cx: &Context<Self>) -> Div {
        let catalog = &self.sheet.catalog;
        let message = match &self.edit {
            Edit::Recording { action, .. } => {
                catalog.tr_args("keys.edit.record", &[&self.sheet.name_for(action)])
            }
            Edit::Conflict {
                chord,
                owner,
                action,
                ..
            } => catalog.tr_args(
                "keys.edit.conflict",
                &[&catalog.keycap(chord), owner, &self.sheet.name_for(action)],
            ),
            Edit::ResetAll { count, .. } => catalog.trn_args(
                "keys.edit.confirm_reset",
                *count as i64,
                &[&self.preset_name()],
            ),
            Edit::Error(key) => catalog.tr(key),
            Edit::Saving => return line.child(SharedString::from(catalog.tr("network.saving"))),
            Edit::Idle => return line,
        };
        let primary = match self.edit {
            Edit::Conflict { .. } => Some(("sheet-replace", catalog.tr("jobs.button.move"))),
            Edit::ResetAll { .. } => Some(("sheet-confirm-reset", catalog.tr("keys.edit.reset"))),
            _ => None,
        };
        let warning = primary.is_some() || matches!(self.edit, Edit::Error(_));
        let banner = banner_ink(ink, warning);
        line.debug_selector(|| "sheet-recording".into())
            .bg(banner.surface)
            .rounded(px(self.corner / 2.))
            .border_1()
            .border_l_2()
            .border_color(banner.accent)
            .px(px(12.))
            .text_color(banner.foreground)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(SharedString::from(message)),
            )
            .when_some(primary, |line, (id, label)| {
                line.child(
                    self.button(id.into(), label, true, &banner)
                        .on_click(cx.listener(|view, _, _, cx| view.confirm(cx))),
                )
            })
            .child(
                self.button(
                    "sheet-cancel".into(),
                    catalog.tr("jobs.button.cancel"),
                    false,
                    &banner,
                )
                .border_1()
                .border_color(banner.rule)
                .on_click(cx.listener(|view, _, _, cx| {
                    view.cancel();
                    cx.notify();
                })),
            )
    }
}
