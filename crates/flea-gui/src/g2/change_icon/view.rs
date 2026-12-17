use super::{
    chrome::{button_look, check_slot, focus_ink, preview_mark},
    keys::{Stop, PRESETS},
    Card, Host, Phase,
};
use crate::{
    g2::{
        context_menus::app_icons, file_ops::palette::CardPalette, settings_pages::input::Field,
        status_feedback::caption::Tracked,
    },
    list::Palette,
    palette::Theme,
};
use flea::ui_logic_file_ops::card;
use gpui::{
    div, prelude::*, px, ClickEvent, Context, Div, ElementId, FontWeight, MouseButton, Stateful,
    Window,
};

impl gpui::Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_editor();
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let palette = CardPalette::from_list(
            &Palette::inherited(&window.text_style(), theme),
            self.corner,
        );
        let scale = f32::from(self.typeface.body) / card::BODY_SIZE;
        let sc = |board: f32| (board * scale).round();
        let editable = self.editable();
        let valid = flea::custom_icons::valid_value(&self.draft);
        let is_dir = self.directory.is_some();
        let preview_side = sc(card::FIELD_LABEL_LINE + card::FIELD_LABEL_GAP + card::BUTTON_HEIGHT);
        let glyph_side = sc(34.);
        let preview = valid.then(|| {
            app_icons::load_for(
                [self.draft.clone()],
                glyph_side,
                Some((window.window_handle(), cx.entity_id())),
                window,
                cx,
            );
            preview_mark(self.draft.clone(), is_dir, glyph_side, palette.muted)
        });
        let label = self.catalog.tr("dialogs.change_icon.input");
        let label_line = sc(card::FIELD_LABEL_LINE);
        let field_label = div()
            .text_size(self.typeface.caption)
            .line_height(px(label_line))
            .text_color(palette.muted)
            .child(Tracked::caption(
                &label,
                &self.catalog.locale().code,
                self.typeface.font.clone(),
                self.typeface.caption,
                px(label_line),
                palette.muted,
            ));
        let field = div()
            .flex()
            .w_full()
            .h(px(sc(card::BUTTON_HEIGHT)))
            .items_center()
            .px(px(sc(8.)))
            .bg(palette.background)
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
        let check_side = sc(18.);
        let tick_side = sc(12.);
        let checkbox = self.directory.map(|checked| {
            let label = self.catalog.tr("dialogs.change_icon.also_directory");
            let focus = self.focus.at(Stop::Directory);
            let focused = focus.is_focused(window);
            let slot = check_slot(
                checked,
                focused,
                check_side,
                tick_side,
                self.corner,
                palette,
            );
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
            .gap(px(sc(8.)))
            .child(slot)
            .child(label)
            .when(editable, |row| {
                row.on_click(cx.listener(|card, event: &ClickEvent, window, cx| {
                    if !matches!(event, ClickEvent::Keyboard(_)) {
                        card.activate(Stop::Directory, window, cx);
                    }
                }))
            })
        });
        let presets = PRESETS.into_iter().enumerate().map(|(index, preset)| {
            self.button(
                ("change-icon-preset", index),
                preset.to_owned(),
                Stop::Preset(index),
                palette,
                scale,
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
            scale,
            editable,
            window,
            cx,
        );
        let cancel = self.button(
            "change-icon-cancel",
            self.catalog.tr("dialogs.output.cancel"),
            Stop::Cancel,
            palette,
            scale,
            self.phase != Phase::Saving,
            window,
            cx,
        );
        let apply = self.button(
            "change-icon-apply",
            self.catalog.tr("dialogs.change_icon.apply"),
            Stop::Apply,
            palette,
            scale,
            editable && valid,
            window,
            cx,
        );
        let width =
            (f32::from(window.viewport_size().width) - sc(2. * card::GAP)).clamp(0., sc(540.));
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(sc(card::NAME_GAP)))
            .child(
                div()
                    .text_size(px(sc(card::TITLE_SIZE)))
                    .font_weight(FontWeight::BOLD)
                    .text_color(palette.foreground)
                    .child(self.catalog.tr("dialogs.change_icon.title")),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(self.typeface.caption)
                    .text_color(palette.muted)
                    .child(self.catalog.tr("jobs.esc")),
            );
        let rule = div()
            .flex_none()
            .h(px(1.))
            .bg(palette.muted_frame.opacity(card::RULE_ALPHA));
        let card = div()
            .id("change-icon-card")
            .debug_selector(|| "change-icon-card".into())
            .w(px(width))
            .flex()
            .flex_col()
            .gap(px(sc(card::GAP)))
            .p(px(sc(card::PADDING)))
            .bg(palette.surface)
            .border_1()
            .border_color(palette.muted_frame)
            .rounded(px(self.corner))
            .text_color(palette.foreground)
            .font_family(self.typeface.font.family.clone())
            .text_size(self.typeface.body)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(rule)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(sc(card::GAP)))
                    .child(
                        div()
                            .size(px(preview_side))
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
                            .gap(px(sc(card::FIELD_LABEL_GAP)))
                            .child(field_label)
                            .child(field),
                    ),
            )
            .child(div().flex().flex_wrap().gap(px(sc(5.))).children(presets))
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
                    .gap(px(sc(card::BUTTON_GAP)))
                    .mt(px(sc(card::BUTTONS_MARGIN)))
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
        scale: f32,
        enabled: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let focus = self.focus.at(stop);
        let focused = focus.is_focused(window);
        let primary = matches!(stop, Stop::Apply);
        let selected_preset = matches!(stop, Stop::Preset(index) if self.draft == PRESETS[index]);
        let look = button_look(primary, focused, enabled, palette);
        let frame = palette.ink(look.frame).unwrap_or(palette.muted_frame);
        let wash = palette
            .ink(look.wash)
            .map(|color| color.opacity(look.wash_alpha))
            .or_else(|| {
                (selected_preset && enabled).then(|| palette.foreground.opacity(card::PRESS_WASH))
            });
        let ring = div()
            .absolute()
            .inset_0()
            .rounded(px(palette.radius))
            .border(px(look.frame_width))
            .border_color(frame);
        let rest_ground = wash.map_or(palette.surface, |fill| palette.surface.blend(fill));
        let hover_bg = rest_ground.blend(palette.foreground.opacity(card::HOVER_WASH));
        let press_bg = rest_ground.blend(palette.foreground.opacity(card::PRESS_WASH));
        crate::accessibility::button(
            div().id(id).track_focus(focus),
            label.clone(),
            selected_preset.then_some(true),
            enabled,
        )
        .relative()
        .h(px((card::BUTTON_HEIGHT * scale).round()))
        .px(px((card::BUTTON_PAD_X * scale).round()))
        .flex()
        .items_center()
        .rounded(px(palette.radius))
        .text_color(palette.ink(look.label).unwrap_or(palette.foreground))
        .opacity(look.alpha)
        .when_some(wash, |button, fill| button.bg(fill))
        .when(enabled, |button| {
            button
                .hover(move |style| style.bg(hover_bg))
                .active(move |style| style.bg(press_bg))
                .on_click(cx.listener(move |card, event: &ClickEvent, window, cx| {
                    if matches!(event, ClickEvent::Keyboard(_)) {
                        return;
                    }
                    card.activate(stop, window, cx);
                    if matches!(stop, Stop::Preset(_)) {
                        window.focus(&card.focus.input, cx);
                    }
                }))
        })
        .child(ring)
        .child(div().relative().child(label))
    }
}
