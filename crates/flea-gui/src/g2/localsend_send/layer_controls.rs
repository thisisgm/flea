//! Device rows and buttons for the LocalSend card, using the shared dialog control language.
use crate::g2::file_ops::{geometry::Metrics, palette::CardPalette};
use flea::ui_logic_file_ops::card::{self, ButtonState};
use flea::ui_logic_send_share::dialogue::Device;
use gpui::{div, prelude::*, px, App, ClickEvent, Div, SharedString, Stateful, Window};

/// One device: the cursor's is the one Enter would send, so it wears the accent behind it.
pub(super) fn peer_row(
    device: &Device,
    cursor: bool,
    interactive: bool,
    metrics: &Metrics,
    palette: &CardPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let name = format!("localsend-peer-{}", device.id);
    let row = div()
        .id(SharedString::from(name.clone()))
        .debug_selector(move || name.clone())
        .h(px(metrics.selection))
        .flex_none()
        .px(px(metrics.button_pad))
        .min_w_0()
        .flex()
        .items_center()
        .rounded(px(palette.radius))
        .text_size(px(metrics.caption))
        .text_color(palette.foreground)
        .truncate()
        .when(cursor && interactive, |row| {
            row.bg(palette.accent_frame.opacity(0.24))
        })
        .when(!interactive, |row| row.text_color(palette.muted))
        .child(SharedString::from(device.label()));
    if interactive {
        row.on_click(on_click)
    } else {
        row
    }
}

/// The buttons the card carries: another look, and the way out. Each keeps its own id.
pub(super) fn button(
    id: &'static str,
    label: &str,
    metrics: &Metrics,
    palette: &CardPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(metrics.button))
        .px(px(metrics.button_pad + card::BORDER))
        .flex_none()
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_size(px(metrics.body))
        .child(SharedString::from(label.to_string()));
    let base = crate::controls::dialog_button(
        base,
        palette.controls,
        palette.radius,
        ButtonState::default(),
    );
    crate::accessibility::button(base, label.to_string(), None, true).on_click(on_click)
}
