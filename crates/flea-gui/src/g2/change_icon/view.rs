use super::{
    chrome::{
        button_look, check_slot, focus_ink, header_row, preview_mark, record_bounds, record_clip,
        reveal_focused, scaled, CARD_WIDTH, CHECK_GAP, CHECK_SIDE, CHECK_TICK, FIELD_PAD_X,
        OUTER_MARGIN_FRACTION, PRESET_GAP, PREVIEW_GLYPH,
    },
    keys::{Stop, PRESETS},
    Card, Host, Phase,
};
use crate::{
    g2::{
        context_menus::app_icons,
        file_ops::{geometry::Metrics, palette::CardPalette},
        settings_pages::input::Field,
        status_feedback::caption::Tracked,
    },
    list::Palette,
    palette::Theme,
};
use flea::ui_logic_file_ops::card;
use gpui::{
    div, prelude::*, px, ClickEvent, Context, Div, ElementId, MouseButton, Role, Stateful, Window,
};

impl gpui::Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_editor();
        self.clip_bounds.set(None);
        self.focused_bounds.set(None);
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let palette = CardPalette::from_list(
            &Palette::inherited(&window.text_style(), theme),
            self.corner,
        );
        let m = Metrics::new(&self.typeface);
        let editable = self.editable();
        let valid = flea::custom_icons::valid_value(&self.draft);
        let is_dir = self.directory.is_some();
        let preview_side = m.label_line + m.label_gap + m.button;
        let glyph_side = scaled(PREVIEW_GLYPH, m.body);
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
        let title = self.catalog.tr("dialogs.change_icon.title");
        let label = self.catalog.tr("dialogs.change_icon.input");
        let field_label = div()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .text_size(self.typeface.caption)
            .line_height(px(m.label_line))
            .text_color(palette.muted)
            .child(Tracked::caption(
                &label,
                &self.catalog.locale().code,
                self.typeface.font.clone(),
                self.typeface.caption,
                px(m.label_line),
                palette.muted,
            ));
        let input_focused = self.focus.input.is_focused(window);
        let field = div()
            .id("change-icon-input")
            .debug_selector(|| "change-icon-input".into())
            .relative()
            .flex()
            .w_full()
            .h(px(m.button))
            .items_center()
            .px(px(scaled(FIELD_PAD_X, m.body)))
            .bg(palette.background)
            .border_1()
            .border_color(focus_ink(
                &self.focus.input,
                window,
                palette,
                palette.accent_frame,
            ))
            .track_focus(&self.focus.input)
            .role(Role::TextInput)
            .aria_label(label)
            .aria_value(self.draft.clone())
            .rounded(px(self.corner))
            .child(Field::mount(cx.entity(), &self.typeface, editable))
            .when(input_focused, |field| {
                field.child(record_bounds(self.focused_bounds.clone()))
            });
        #[cfg(test)]
        let input_a11y = super::chrome::snap_a11y(&field);
        let check_side = scaled(CHECK_SIDE, m.body);
        let tick_side = scaled(CHECK_TICK, m.body);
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
            .debug_selector(|| "change-icon-directory".into())
            .relative()
            .flex()
            .items_center()
            .gap(px(scaled(CHECK_GAP, m.body)))
            .child(slot)
            .child(label)
            .when(focused, |row| {
                row.child(record_bounds(self.focused_bounds.clone()))
            })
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
                &m,
                editable,
                window,
                cx,
            )
            .debug_selector(move || format!("change-icon-preset-{index}"))
        });
        let reset = self
            .button(
                "change-icon-reset",
                self.catalog.tr("dialogs.change_icon.reset"),
                Stop::Reset,
                palette,
                &m,
                editable,
                window,
                cx,
            )
            .debug_selector(|| "change-icon-reset".into());
        let cancel = self
            .button(
                "change-icon-cancel",
                self.catalog.tr("dialogs.output.cancel"),
                Stop::Cancel,
                palette,
                &m,
                self.phase != Phase::Saving,
                window,
                cx,
            )
            .debug_selector(|| "change-icon-cancel".into());
        let apply = self
            .button(
                "change-icon-apply",
                self.catalog.tr("dialogs.change_icon.apply"),
                Stop::Apply,
                palette,
                &m,
                editable && valid,
                window,
                cx,
            )
            .debug_selector(|| "change-icon-apply".into());
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 2. * m.gap).clamp(0., scaled(CARD_WIDTH, m.body));
        let outer_margin = m
            .gap
            .min((f32::from(viewport.height) * OUTER_MARGIN_FRACTION).floor());
        let max_height = (f32::from(viewport.height) - 2. * outer_margin).max(0.);
        let header = header_row(
            title.clone(),
            self.catalog.tr("jobs.esc"),
            self.typeface.caption,
            &m,
            palette,
        );
        let rule = div()
            .flex_none()
            .h(px(card::RULE))
            .bg(palette.muted_frame.opacity(card::RULE_ALPHA));
        let body = div()
            .id("change-icon-body")
            .debug_selector(|| "change-icon-body".into())
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(m.gap))
            .overflow_y_scroll()
            .track_scroll(&self.body_scroll)
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(record_clip(self.clip_bounds.clone()))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(m.gap))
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
                            .gap(px(m.label_gap))
                            .child(field_label)
                            .child(field),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .gap(px(scaled(PRESET_GAP, m.body)))
                    .children(presets),
            )
            .children(checkbox.map(|row| row.flex_none()))
            .when(self.phase == Phase::Failed, |body| {
                body.child(
                    div()
                        .debug_selector(|| "change-icon-error".into())
                        .flex_none()
                        .text_color(palette.error_on_surface)
                        .child(self.catalog.tr("dialogs.change_icon.failed"))
                        .child(div().child(self.error.clone())),
                )
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(m.button_gap))
                    .mt(px(m.buttons_margin))
                    .child(reset)
                    .child(cancel)
                    .child(apply),
            );
        let card = div()
            .id("change-icon-card")
            .debug_selector(|| "change-icon-card".into())
            .role(Role::Dialog)
            .aria_label(title)
            .w(px(width))
            .max_h(px(max_height))
            .flex()
            .flex_col()
            .gap(px(m.gap))
            .p(px(m.padding))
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
            .child(body);
        #[cfg(test)]
        {
            *self.rendered_a11y.borrow_mut() = Some((super::chrome::snap_a11y(&card), input_a11y));
        }
        let (scroll, clip, focused_slot, pending) = (
            self.body_scroll.clone(),
            self.clip_bounds.clone(),
            self.focused_bounds.clone(),
            self.pending_reveal.clone(),
        );
        let wrapped = div()
            .on_children_prepainted(move |_, window, _| {
                if reveal_focused(&scroll, &clip, &focused_slot, &pending) {
                    window.refresh();
                }
            })
            .child(card);
        crate::g2::file_ops::view::scrim(&palette, 0, wrapped)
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
        m: &Metrics,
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
            .or_else(|| selected_preset.then(|| palette.foreground.opacity(card::PRESS_WASH)));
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
        .h(px(m.button))
        .px(px(m.button_pad + card::BORDER))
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
                        card.request_reveal();
                    }
                }))
        })
        .when(focused, |button| {
            button.child(record_bounds(self.focused_bounds.clone()))
        })
        .child(ring)
        .child(div().relative().child(label))
    }
}
