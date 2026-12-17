use crate::{
    g2::{context_menus::app_icons, file_ops::palette::CardPalette},
    row::marks::Mark,
};
use flea::ui_logic_file_ops::card;
use gpui::{
    canvas, div, prelude::*, px, AnyElement, FocusHandle, Hsla, TransformationMatrix, Window,
};

// Board-size geometry at card::BODY_SIZE (14 px), scaled with the live body stop.
pub(super) const CARD_WIDTH: f32 = 606.;
pub(super) const FIELD_PAD_X: f32 = 8.;
pub(super) const PRESET_GAP: f32 = 6.;
pub(super) const PREVIEW_GLYPH: f32 = 34.;
pub(super) const CHECK_SIDE: f32 = 18.;
pub(super) const CHECK_TICK: f32 = 12.;
pub(super) const CHECK_GAP: f32 = 8.;
pub(super) const OUTER_MARGIN_FRACTION: f32 = 0.04;

pub(super) fn scaled(board: f32, body: f32) -> f32 {
    (board * body / card::BODY_SIZE).round()
}

pub(super) fn check_slot(
    checked: bool,
    focused: bool,
    check_side: f32,
    tick_side: f32,
    corner: f32,
    palette: CardPalette,
) -> AnyElement {
    let check_box = div()
        .size(px(check_side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .border_2()
        .rounded(px(corner / 2.))
        .border_color(if checked || focused {
            palette.foreground
        } else {
            palette.muted_frame
        })
        .when(checked, |mark| {
            mark.bg(palette.foreground)
                .child(crate::g2::settings_pages::marks::mark(
                    "checkmark-bold",
                    tick_side,
                    palette.surface,
                ))
        });
    // A focused filled box takes an outer ring 2px outside it, matching Permissions/Settings.
    if focused && checked {
        div()
            .relative()
            .flex_none()
            .child(check_box)
            .child(
                div()
                    .absolute()
                    .top(px(-2.))
                    .left(px(-2.))
                    .right(px(-2.))
                    .bottom(px(-2.))
                    .border_1()
                    .border_color(palette.foreground)
                    .rounded(px(corner / 2.)),
            )
            .into_any_element()
    } else {
        check_box.into_any_element()
    }
}

pub(super) fn button_look(
    primary: bool,
    focused: bool,
    enabled: bool,
    palette: CardPalette,
) -> card::ButtonLook {
    card::look(card::ButtonState {
        primary,
        focused,
        disabled: !enabled,
        rest_is_foreground: palette.accent_frame == palette.foreground,
        ..Default::default()
    })
}

pub(super) fn preview_mark(path: String, is_dir: bool, logical: f32, ink: Hsla) -> AnyElement {
    let fallback = if is_dir || path.starts_with("folder") {
        "folder"
    } else {
        "file"
    };
    canvas(
        |_, _, _| (),
        move |at, _, window, cx| {
            if !app_icons::paint(&path, logical, at, window, cx) {
                let (key, data) = Mark::for_row(fallback, 0).svg();
                let _ =
                    window.paint_svg(at, key, Some(data), TransformationMatrix::unit(), ink, cx);
            }
        },
    )
    .size(px(logical))
    .flex_none()
    .into_any_element()
}

pub(super) fn focus_ink(
    focus: &FocusHandle,
    window: &Window,
    palette: CardPalette,
    focused: Hsla,
) -> Hsla {
    if focus.is_focused(window) {
        focused
    } else {
        palette.muted_frame
    }
}
