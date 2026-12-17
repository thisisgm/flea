use crate::{
    g2::{
        context_menus::app_icons,
        file_ops::{geometry::Metrics, palette::CardPalette},
    },
    row::marks::Mark,
};
use flea::ui_logic_file_ops::card;
use gpui::{
    canvas, div, prelude::*, px, AnyElement, Bounds, Div, FocusHandle, FontWeight, Hsla, Pixels,
    ScrollHandle, TransformationMatrix, Window,
};
use std::{cell::Cell, rc::Rc};

pub(super) fn header_row(
    title: String,
    esc: String,
    caption_size: Pixels,
    m: &Metrics,
    palette: CardPalette,
) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(m.name_gap))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(m.title))
                .font_weight(FontWeight::BOLD)
                .text_color(palette.foreground)
                .child(title),
        )
        .child(
            div()
                .flex_none()
                .text_size(caption_size)
                .text_color(palette.muted)
                .child(esc),
        )
}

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

pub(super) fn record_clip(slot: Rc<Cell<Option<Bounds<Pixels>>>>) -> AnyElement {
    canvas(
        move |_, window, _| slot.set(Some(window.content_mask().bounds)),
        |_, _, _, _| (),
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

pub(super) fn record_bounds(slot: Rc<Cell<Option<Bounds<Pixels>>>>) -> AnyElement {
    canvas(move |bounds, _, _| slot.set(Some(bounds)), |_, _, _, _| ())
        .absolute()
        .inset_0()
        .into_any_element()
}

pub(super) fn reveal_focused(
    scroll: &ScrollHandle,
    clip: &Cell<Option<Bounds<Pixels>>>,
    focused: &Cell<Option<Bounds<Pixels>>>,
    pending: &Cell<bool>,
    window: &mut Window,
) {
    if !pending.get() {
        return;
    }
    let (Some(control), Some(clip)) = (focused.get(), clip.get()) else {
        return;
    };
    let top = control.top() - px(card::BORDER);
    let bottom = control.bottom() + px(card::BORDER);
    let delta = if top < clip.top() {
        clip.top() - top
    } else if bottom > clip.bottom() {
        clip.bottom() - bottom
    } else {
        px(0.)
    };
    let mut offset = scroll.offset();
    let max_y = scroll.max_offset().y;
    offset.y = (offset.y + delta).clamp(-max_y, px(0.));
    let changed = offset != scroll.offset();
    scroll.set_offset(offset);
    pending.set(false);
    if changed {
        // Window::refresh is ignored during DrawPhase::Prepaint; schedule one next frame instead.
        window.on_next_frame(|window, _| window.refresh());
    }
}

#[cfg(test)]
#[derive(Clone, Debug)]
pub(super) struct A11ySnap {
    pub(super) has_id: bool,
    pub(super) role: Option<gpui::Role>,
    pub(super) label: Option<String>,
    pub(super) value: Option<String>,
    pub(super) can_focus: bool,
}

#[cfg(test)]
pub(super) fn snap_a11y<E: gpui::Element>(element: &E) -> A11ySnap {
    let role = element.a11y_role();
    let (label, value, can_focus) = match role {
        Some(role) => {
            let mut node = gpui::accesskit::Node::new(role);
            element.write_a11y_info(&mut node);
            (
                node.label().map(str::to_owned),
                node.value().map(str::to_owned),
                node.supports_action(gpui::accesskit::Action::Focus),
            )
        }
        None => (None, None, false),
    };
    A11ySnap {
        has_id: element.id().is_some(),
        role,
        label,
        value,
        can_focus,
    }
}
