use super::{Card, Host, Phase};
use crate::{
    g2::{context_menus::app_icons, file_ops::palette::CardPalette, settings_pages::input::Field},
    list::Palette,
    palette::Theme,
};
use gpui::{div, prelude::*, px, Context, Div, ElementId, MouseButton, Stateful, Window};

use super::keys::{Stop, PRESETS};
use gpui::{FocusHandle, Hsla};

impl gpui::Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_editor();
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let palette = CardPalette::from_list(
            &Palette::inherited(&window.text_style(), theme),
            self.corner,
        );
        let editable = self.editable();
        let valid = flea::custom_icons::valid_value(&self.draft);
        let preview = valid.then(|| {
            app_icons::load_for(
                [self.draft.clone()],
                40.,
                Some((window.window_handle(), cx.entity_id())),
                window,
                cx,
            );
            app_icons::mark(self.draft.clone(), 40., palette.muted)
        });
        let label = self.catalog.tr("dialogs.change_icon.input");
        let field = div()
            .flex()
            .flex_1()
            .h(px(36.))
            .items_center()
            .px(px(8.))
            .border_1()
            .border_color(focus_ink(
                &self.focus.input,
                window,
                palette,
                palette.accent_frame,
            ))
            .track_focus(&self.focus.input)
            .rounded(px(self.corner))
            .child(Field::mount(cx.entity(), &self.typeface, editable));
        let checkbox = self.directory.map(|checked| {
            let label = self.catalog.tr("dialogs.change_icon.also_directory");
            let focus = self.focus.at(Stop::Directory);
            crate::accessibility::checkbox(
                div().id("change-icon-directory").track_focus(focus),
                label.clone(),
                if checked {
                    gpui::accesskit::Toggled::True
                } else {
                    gpui::accesskit::Toggled::False
                },
                editable,
            )
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .size(px(14.))
                    .border_1()
                    .border_color(focus_ink(focus, window, palette, palette.foreground))
                    .when(checked, |mark| mark.bg(palette.accent)),
            )
            .child(label)
            .when(editable, |row| {
                row.on_click(cx.listener(|card, _, window, cx| {
                    card.activate(Stop::Directory, window, cx);
                }))
            })
        });
        let presets = PRESETS.into_iter().enumerate().map(|(index, preset)| {
            self.button(
                ("change-icon-preset", index),
                preset.to_owned(),
                Stop::Preset(index),
                palette,
                editable,
                window,
                cx,
            )
        });
        let reset = self.button(
            "change-icon-reset",
            self.catalog.tr("dialogs.change_icon.reset"),
            Stop::Reset,
            palette,
            editable,
            window,
            cx,
        );
        let cancel = self.button(
            "change-icon-cancel",
            self.catalog.tr("dialogs.output.cancel"),
            Stop::Cancel,
            palette,
            self.phase != Phase::Saving,
            window,
            cx,
        );
        let apply = self.button(
            "change-icon-apply",
            self.catalog.tr("dialogs.change_icon.apply"),
            Stop::Apply,
            palette,
            editable && valid,
            window,
            cx,
        );
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(0., 490.);
        let card = div()
            .id("change-icon-card")
            .debug_selector(|| "change-icon-card".into())
            .w(px(width))
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .bg(palette.surface)
            .border_1()
            .border_color(palette.muted_frame)
            .rounded(px(self.corner))
            .text_color(palette.foreground)
            .font_family(self.typeface.font.family.clone())
            .text_size(self.typeface.body)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.catalog.tr("dialogs.change_icon.title")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(64.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .border_1()
                            .border_color(palette.muted_frame)
                            .rounded(px(self.corner))
                            .children(preview),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_color(palette.muted).child(label))
                            .child(field),
                    ),
            )
            .child(div().flex().flex_wrap().gap(px(5.)).children(presets))
            .children(checkbox)
            .when(self.phase == Phase::Failed, |card| {
                card.child(
                    div()
                        .text_color(palette.error_on_surface)
                        .child(self.catalog.tr("dialogs.change_icon.failed"))
                        .child(div().child(self.error.clone())),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(8.))
                    .child(reset)
                    .child(cancel)
                    .child(apply),
            );
        crate::g2::file_ops::view::scrim(&palette, 0, div().child(card))
            .track_focus(&self.scrim_focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|card, _, window, cx| {
                    if card.phase != Phase::Saving {
                        card.close(window, cx);
                    }
                }),
            )
    }
}

impl Card {
    #[allow(clippy::too_many_arguments)]
    fn button(
        &self,
        id: impl Into<ElementId>,
        label: String,
        stop: Stop,
        palette: CardPalette,
        enabled: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let focus = self.focus.at(stop);
        let primary = matches!(stop, Stop::Apply) && enabled;
        let ink = if matches!(stop, Stop::Preset(_)) {
            palette.accent_frame
        } else {
            palette.foreground
        };
        let mut body = div().px(px(9.)).py(px(5.));
        if primary {
            let inset = if focus.is_focused(window) {
                palette.surface
            } else {
                palette.accent
            };
            body = body
                .px(px(8.))
                .py(px(4.))
                .border_1()
                .border_color(inset)
                .rounded(px((palette.radius - 1.).max(0.)))
                .bg(palette.accent);
        }
        crate::accessibility::button(
            div().id(id).track_focus(focus),
            label.clone(),
            None,
            enabled,
        )
        .border_1()
        .border_color(focus_ink(focus, window, palette, ink))
        .rounded(px(palette.radius))
        .text_color(if primary {
            palette.background
        } else {
            palette.foreground
        })
        .when(!enabled, |div| div.opacity(0.5))
        .when(enabled, |button| {
            button.on_click(cx.listener(move |card, _, window, cx| {
                card.activate(stop, window, cx);
                if matches!(stop, Stop::Preset(_)) {
                    window.focus(&card.focus.input, cx);
                }
            }))
        })
        .child(body.child(label))
    }
}

fn focus_ink(focus: &FocusHandle, window: &Window, palette: CardPalette, focused: Hsla) -> Hsla {
    if focus.is_focused(window) {
        focused
    } else {
        palette.muted_frame
    }
}
