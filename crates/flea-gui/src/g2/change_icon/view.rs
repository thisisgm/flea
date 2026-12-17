use super::{Card, Host, Phase};
use crate::{
    g2::{context_menus::app_icons, file_ops::palette::CardPalette, settings_pages::input::Field},
    list::Palette,
    palette::Theme,
};
use gpui::{div, prelude::*, px, Context, Div, ElementId, MouseButton, Stateful, Window};

const PRESETS: [&str; 8] = [
    "folder-code",
    "folder-documents",
    "folder-music",
    "folder-pictures",
    "folder-videos",
    "folder-download",
    "star",
    "bookmark",
];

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
            .border_color(palette.muted_frame)
            .rounded(px(self.corner))
            .child(Field::mount(cx.entity(), &self.typeface, editable));
        let checkbox = self.directory.map(|checked| {
            let label = self.catalog.tr("dialogs.change_icon.also_directory");
            crate::accessibility::checkbox(
                div().id("change-icon-directory"),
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
                    .border_color(palette.muted_frame)
                    .when(checked, |mark| mark.bg(palette.accent)),
            )
            .child(label)
            .when(editable, |row| {
                row.on_click(cx.listener(|card, _, _, cx| {
                    card.directory = card.directory.map(|checked| !checked);
                    cx.notify();
                }))
            })
        });
        let presets = PRESETS.into_iter().enumerate().map(|(index, preset)| {
            button(
                ("change-icon-preset", index),
                preset.to_owned(),
                palette,
                false,
                editable,
            )
            .when(editable, |button| {
                button.on_click(cx.listener(move |card, _, window, cx| {
                    card.draft = preset.to_owned();
                    card.phase = Phase::Ready;
                    card.sync_editor();
                    window.focus(&card.focus, cx);
                    cx.notify();
                }))
            })
        });
        let reset = button(
            "change-icon-reset",
            self.catalog.tr("dialogs.change_icon.reset"),
            palette,
            false,
            editable,
        )
        .when(editable, |button| {
            button.on_click(cx.listener(|card, _, window, cx| card.save(true, window, cx)))
        });
        let cancel = button(
            "change-icon-cancel",
            self.catalog.tr("dialogs.output.cancel"),
            palette,
            false,
            self.phase != Phase::Saving,
        )
        .when(self.phase != Phase::Saving, |button| {
            button.on_click(cx.listener(|card, _, window, cx| card.close(window, cx)))
        });
        let apply = button(
            "change-icon-apply",
            self.catalog.tr("dialogs.change_icon.apply"),
            palette,
            true,
            editable && valid,
        )
        .when(editable && valid, |button| {
            button.on_click(cx.listener(|card, _, window, cx| card.save(false, window, cx)))
        });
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
                        .child(self.catalog.tr("dialogs.change_icon.failed")),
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
            .track_focus(&self.focus)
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

fn button(
    id: impl Into<ElementId>,
    label: String,
    palette: CardPalette,
    primary: bool,
    enabled: bool,
) -> Stateful<Div> {
    let button = crate::accessibility::button(div().id(id), label.clone(), None, enabled);
    let ink = if primary && enabled {
        palette.background
    } else {
        palette.foreground
    };
    button
        .px(px(9.))
        .py(px(5.))
        .border_1()
        .border_color(palette.muted_frame)
        .rounded(px(palette.radius))
        .text_color(ink)
        .when(primary && enabled, |div| div.bg(palette.accent))
        .when(!enabled, |div| div.opacity(0.5))
        .child(label)
}
