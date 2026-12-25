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
        ..*ink
    }
}

impl SheetView {
    fn preset_name(&self) -> String {
        self.sheet.catalog.tr(match self.sheet.preset.as_str() {
            "mac" => "settings.choice.preset_mac",
            "vim" => "settings.choice.preset_vim",
            "windows" => "settings.choice.preset_windows",
            "commander" => "settings.choice.preset_commander",
            _ => "settings.choice.preset_default",
        })
    }

    pub(super) fn preset_label(&self) -> String {
        let count = self.sheet.bindings.facts.keys.bindings.len();
        if count == 0 {
            return self.preset_name();
        }
        let formatted = self.sheet.catalog.locale().format_count(count as i64);
        self.sheet
            .catalog
            .tr_args("keys.edit.preset", &[&self.preset_name(), &formatted])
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
            Edit::Saving => {
                let text = catalog.tr("network.saving");
                return line
                    .relative()
                    .child(crate::accessibility::announcement(
                        "sheet-banner-live",
                        text.clone(),
                        false,
                    ))
                    .child(SharedString::from(text));
            }
            Edit::Idle => return line,
        };
        let primary = match self.edit {
            Edit::Conflict { .. } => Some(("sheet-replace", catalog.tr("jobs.button.move"))),
            Edit::ResetAll { .. } => Some(("sheet-confirm-reset", catalog.tr("keys.edit.reset"))),
            _ => None,
        };
        let warning = primary.is_some() || matches!(self.edit, Edit::Error(_));
        let banner = banner_ink(ink, warning);
        line.relative()
            .debug_selector(|| "sheet-recording".into())
            .bg(banner.surface)
            .rounded(px(self.corner / 2.))
            .border_1()
            .border_l_2()
            .border_color(banner.accent)
            .px(px(12.))
            .text_color(banner.foreground)
            .child(crate::accessibility::announcement(
                "sheet-banner-live",
                message.clone(),
                warning,
            ))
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
                    self.edit_button(id.into(), label, &banner, id == "sheet-replace")
                        .flex_none()
                        .on_click(cx.listener(|view, _, _, cx| view.confirm(cx))),
                )
            })
            .child(
                self.edit_button(
                    "sheet-cancel".into(),
                    catalog.tr("jobs.button.cancel"),
                    &banner,
                    false,
                )
                .flex_none()
                .on_click(cx.listener(|view, _, _, cx| {
                    view.cancel();
                    cx.notify();
                })),
            )
    }
}
