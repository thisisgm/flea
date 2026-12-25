//! The LocalSend card as it is drawn: one centred card over the panes, on the window's scrim.
use super::layer_controls::{button, peer_row};
use crate::g2::file_ops::{geometry::Metrics, palette::CardPalette};
use crate::state::Shell;
use flea::ui_logic_file_ops::card::{self, Kind};
use flea::ui_logic_send_share::dialogue::Phase;
use gpui::{
    div, prelude::*, px, relative, AnyElement, Context, Div, FontWeight, SharedString, Stateful,
    Window,
};

impl Shell {
    /// The card's layer, or None while no card stands. Drawn last, over every other layer.
    pub(crate) fn localsend_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.localsend_showing() {
            return None;
        }
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let palette =
            CardPalette::from_theme(&window.text_style(), theme, crate::compositor::corner(cx));
        let i18n = self.locale.catalog.clone();
        let scroll = self.menu.providers.localsend.scroll.clone();
        let title = i18n.tr("menu.row.localsend");
        let viewport = window.viewport_size();
        let metrics = Metrics::new(&self.active_typeface());
        let width = metrics.width(Kind::Collide, f32::from(viewport.width));
        let room = metrics.body_room(f32::from(viewport.height));
        // Read the card out first, so its own click handlers may take the shell back.
        let (caption, urgent, shows, cursor, sending, pickable, retryable) = {
            let card = &self.menu.providers.localsend.model;
            let shows = if !card.devices.is_empty()
                && !matches!(card.phase, Phase::Sending | Phase::Failed)
            {
                card.devices.clone()
            } else {
                Vec::new()
            };
            (
                card.caption(&i18n),
                card.phase.urgent(),
                shows,
                card.cursor,
                card.phase.sending(),
                card.phase.pickable(),
                card.phase.retryable(),
            )
        };
        let ink = if urgent {
            palette.error_on_surface
        } else {
            palette.muted
        };
        let body = div()
            .w(px(width))
            .p(px(metrics.padding))
            .flex()
            .flex_col()
            .gap(px(metrics.gap))
            .bg(palette.surface)
            .border_1()
            .border_color(palette.muted_frame)
            .rounded(px(palette.radius))
            .font_family(self.active_typeface().font.family.clone())
            .text_size(px(metrics.body))
            .line_height(relative(card::LINE))
            .text_color(palette.foreground)
            .child(
                div()
                    .flex_none()
                    .text_size(px(metrics.title))
                    .font_weight(FontWeight::BOLD)
                    .text_color(palette.foreground)
                    .child(SharedString::from(title.clone())),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(card::BORDER))
                    .bg(palette.muted_frame.opacity(0.4)),
            )
            .child(
                div()
                    .id("localsend-body")
                    .debug_selector(|| "localsend-body".into())
                    .flex()
                    .flex_col()
                    .gap(px(metrics.gap))
                    .max_h(px(room))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    // Keep the caption slot present, including while a blank caption is announced.
                    .child(
                        div()
                            .flex_none()
                            .min_h(px(metrics.caption * card::LINE))
                            .min_w_0()
                            .text_size(px(metrics.caption))
                            .text_color(ink)
                            .child(SharedString::from(caption.clone())),
                    )
                    .children(shows.iter().enumerate().map(|(index, device)| {
                        let picked = cursor == index;
                        peer_row(
                            device,
                            picked,
                            pickable,
                            &metrics,
                            &palette,
                            cx.listener(move |shell, _, window, cx| {
                                shell.localsend_row(index, window, cx);
                            }),
                        )
                    })),
            )
            // The mouse way out, beside the look: Retry only when there is something to retry.
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(metrics.button_gap))
                    .mt(px(metrics.buttons_margin))
                    .when(retryable, |row| {
                        row.child(button(
                            "localsend-scan-again",
                            &i18n.tr("jobs.button.retry"),
                            &metrics,
                            &palette,
                            cx.listener(|shell, _, window, cx| {
                                let effects = shell.menu.providers.localsend.model.scan_again();
                                shell.localsend_effects(effects, window, cx);
                            }),
                        ))
                    })
                    .child(button(
                        "localsend-leave",
                        &i18n.tr(if sending { "card.cancel" } else { "card.close" }),
                        &metrics,
                        &palette,
                        cx.listener(|shell, _, window, cx| {
                            let effects = shell.menu.providers.localsend.model.leave();
                            shell.localsend_effects(effects, window, cx);
                        }),
                    )),
            );
        let card = crate::accessibility::dialog(
            div().relative().id("localsend-card").child(body),
            title,
            caption,
        );
        Some(frame(&palette, card).into_any_element())
    }

    /// A device row's click: the cursor goes there and the send starts, as a menu leaf would.
    fn localsend_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let effects = {
            let card = &mut self.menu.providers.localsend.model;
            if !card.phase.pickable() || index >= card.devices.len() {
                Vec::new()
            } else {
                card.cursor = index;
                card.confirm()
            }
        };
        self.localsend_effects(effects, window, cx);
    }
}

/// The card over the whole window, eating every click and wheel behind it.
fn frame(palette: &CardPalette, card: impl IntoElement) -> Stateful<Div> {
    div()
        .id("localsend-card-scrim")
        .debug_selector(|| "localsend-card-scrim".into())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .bg(palette.background.opacity(card::scrim_alpha(0)))
        .flex()
        .items_center()
        .justify_center()
        .child(card)
}
