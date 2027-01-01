//! The shared fill, edge and corner recipes for keyboard controls.
pub(crate) use crate::palette::controls::{Colors, CURSOR, MARK, ROW_FOCUS, ROW_HOVER};

use gpui::{
    canvas, div, fill, prelude::*, px, Bounds, Div, Hsla, Pixels, SharedString, Stateful, Window,
};

pub(crate) const THUMB: f32 = 0.72;
pub(crate) const THUMB_HOVER: f32 = 0.82;
pub(crate) const THUMB_PRESS: f32 = 0.92;
pub(crate) const EDGE: f32 = 2.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorEdge {
    #[default]
    Visible,
    Covered,
}

pub(crate) fn snapped(mut bounds: Bounds<Pixels>, window: &Window) -> Bounds<Pixels> {
    bounds.origin.x = window.pixel_snap(bounds.origin.x);
    bounds.origin.y = window.pixel_snap(bounds.origin.y);
    bounds
}

pub(crate) fn toolbar(button: Stateful<Div>, colors: Colors) -> Stateful<Div> {
    button
        .hover(move |s| s.bg(colors.secondary[1]))
        .active(move |s| s.bg(colors.secondary[2]))
}

pub(crate) fn even_px(size: f32) -> f32 {
    2. * (size / 2.).round()
}

pub(crate) enum Radius {
    Standard,
    Small,
    Well(f32),
    Keycap,
}

pub(crate) fn control_radius(corner: f32, kind: Radius) -> f32 {
    if corner <= 0. {
        return 0.;
    }
    let standard = corner.min(5.);
    match kind {
        Radius::Standard => standard,
        Radius::Small => corner.min(3.),
        Radius::Well(inset) => standard + inset,
        Radius::Keycap => (corner / 2.).min(4.),
    }
}

pub(crate) fn paint_edge(mut bounds: Bounds<Pixels>, ink: Hsla, window: &mut Window) {
    let left = window.pixel_snap(bounds.left());
    bounds.size.width = (window.pixel_snap(bounds.left() + px(EDGE)) - left).min(bounds.size.width);
    bounds.origin.x = left;
    window.paint_quad(fill(bounds, ink));
}

pub(crate) fn paint_field(
    bounds: Bounds<Pixels>,
    colors: Colors,
    corner: f32,
    active: bool,
    refused: bool,
    window: &mut Window,
) {
    let (fill, border, width) = field_paint(colors, active, refused);
    window.paint_quad(gpui::quad(
        bounds,
        px(control_radius(corner, Radius::Standard)),
        fill,
        px(width),
        border,
        gpui::BorderStyle::Solid,
    ));
}

pub(crate) fn field_paint(colors: Colors, focused: bool, refused: bool) -> (Hsla, Hsla, f32) {
    let fill = match (focused, refused) {
        (true, true) => colors.field_error_focus,
        (false, true) => colors.field_error,
        (true, false) => colors.field_focus,
        (false, false) => colors.field,
    };
    if focused {
        (fill, colors.focus, EDGE)
    } else {
        (fill, colors.field_border(false), 1.)
    }
}

pub(crate) fn edge(ink: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint_edge(bounds, ink, window),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub(crate) fn row_wash(colors: Colors, focused: bool, hovered: bool) -> Hsla {
    colors.fg.opacity(if focused {
        ROW_FOCUS
    } else if hovered {
        ROW_HOVER
    } else {
        0.
    })
}

pub(crate) fn focus_row<E: Styled + ParentElement>(
    row: E,
    colors: Colors,
    corner: f32,
    focused: bool,
) -> E {
    focus_row_edge(row, colors, corner, focused.then_some(colors.focus))
}

pub(crate) fn focus_row_edge<E: Styled + ParentElement>(
    row: E,
    colors: Colors,
    corner: f32,
    focus: Option<Hsla>,
) -> E {
    let row = row
        .relative()
        .rounded_r(px(control_radius(corner, Radius::Standard)));
    if let Some(ink) = focus {
        row.bg(row_wash(colors, true, false)).child(edge(ink))
    } else {
        row
    }
}

pub(crate) fn text_field<E: Styled + ParentElement>(
    field: E,
    colors: Colors,
    corner: f32,
    focused: bool,
) -> E {
    let (fill, ink, width) = field_paint(colors, focused, false);
    let radius = control_radius(corner, Radius::Standard);
    field
        .relative()
        .rounded(px(radius))
        .bg(fill)
        .child(frame(ink, width, radius, 0.))
}

fn frame(ink: Hsla, width: f32, radius: f32, outset: f32) -> Div {
    div()
        .absolute()
        .inset(px(-outset))
        .rounded(px(radius))
        .border(px(width))
        .border_color(ink)
}

pub(crate) fn hover_row(
    row: Stateful<Div>,
    colors: Colors,
    focused: bool,
    enabled: bool,
) -> Stateful<Div> {
    row.when(enabled && !focused, |row| {
        row.hover(move |style| style.bg(row_wash(colors, false, true)))
    })
}

pub(crate) fn button_plate(
    button: Stateful<Div>,
    corner: f32,
    ink: Hsla,
    (hover_fill, hover_ink): (Hsla, Hsla),
) -> Stateful<Div> {
    let pressed = crate::palette::opaque_label(hover_ink, hover_fill);
    button
        .rounded(px(control_radius(corner, Radius::Standard)))
        .text_color(ink)
        .hover(move |style| style.bg(hover_fill).text_color(hover_ink))
        .active(move |style| style.bg(hover_ink).text_color(pressed))
}

pub(crate) fn checkbox_fill(colors: Colors, checked: bool) -> Hsla {
    colors.focus.opacity(if checked { 1. } else { 0. })
}

pub(crate) fn checkbox_tick_size(side: f32) -> f32 {
    even_px(side * (14. / 18.))
}

pub(crate) fn checkbox(colors: Colors, corner: f32, size: Pixels, filled: bool) -> Div {
    checkbox_state(colors, corner, size, filled, true)
}

pub(crate) fn checkbox_border(colors: Colors, enabled: bool) -> Hsla {
    if enabled {
        return colors.off;
    }
    let ground = crate::palette::color(colors.segments.ghost);
    let softened = crate::palette::role(ground.mix(crate::palette::color(colors.off), 0.55));
    crate::palette::on_ground(softened, ground, 3.)
}

pub(crate) fn checkbox_state(
    colors: Colors,
    corner: f32,
    size: Pixels,
    filled: bool,
    enabled: bool,
) -> Div {
    let ink = checkbox_border(colors, enabled);
    div()
        .size(size)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(control_radius(corner, Radius::Small)))
        .bg(if enabled {
            checkbox_fill(colors, filled)
        } else {
            colors.segments.ghost
        })
        .when(!filled || !enabled, |shape| {
            shape.border_2().border_color(ink)
        })
}

/// Theme.hitMin, the smallest box a pointer target answers on.
pub(crate) const HIT_MIN: f32 = 24.;

pub(crate) fn password_eye_ink(colors: Colors, resting: Hsla, focused: bool) -> Hsla {
    if focused {
        button_paint(
            colors,
            flea::ui_logic_file_ops::card::ButtonState {
                focused,
                ..Default::default()
            },
        )
        .label
    } else {
        resting
    }
}

pub(crate) fn password_eye(
    id: impl Into<gpui::ElementId>,
    label: String,
    size: Pixels,
    colors: Colors,
    corner: f32,
    focused: bool,
    enabled: bool,
) -> Stateful<Div> {
    let eye = div()
        .id(id)
        .relative()
        .size(size.max(px(HIT_MIN)))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden();
    tooltip(
        crate::accessibility::button(eye, label.clone(), None, enabled),
        label,
    )
    .when(focused && enabled, |eye| {
        let state = flea::ui_logic_file_ops::card::ButtonState {
            focused,
            ..Default::default()
        };
        dialog_button(eye.aria_active_descendant(), colors, corner, state)
    })
}

mod button;
pub(crate) use button::{
    button_fill, button_frame, button_height, button_pad, button_paint, center_control_label,
    control_label_lift, dialog_button, secondary_plate, secondary_plate_on_row, BUTTON_PAD,
};
#[cfg(test)]
pub(crate) use button::{washed_secondary_paint, ButtonPaint};

mod segments;
mod slider;
#[cfg(test)]
pub(crate) use segments::{assert_option_fits, segment_hit_points};
pub(crate) use segments::{
    dialog_checkbox_row, focus_track, focus_track_insets, SegmentMetrics, SegmentedTrack,
    INLINE_MAX,
};
pub(crate) use slider::{paint_slider, paint_slider_parts};
mod tooltip;
#[cfg(test)]
pub(crate) use tooltip::live_anchor_count;
pub(crate) use tooltip::{tip_plate, tooltip, TIP_GAP};

pub(crate) fn cursor_wash(foreground: Hsla, focused: bool) -> Hsla {
    foreground.opacity(if focused { CURSOR } else { ROW_FOCUS })
}

pub(crate) fn paint_cursor(
    bounds: Bounds<Pixels>,
    plane: Hsla,
    wash: Hsla,
    colors: Colors,
    strong: bool,
    corner: f32,
    window: &mut Window,
) {
    let (wash, edge) = if strong {
        (backed_wash(plane, wash, colors.focus), colors.focus)
    } else {
        (wash, colors.quiet)
    };
    paint_plate(bounds, wash, corner, window);
    paint_edge(bounds, edge, window);
}

// Give a row a local backing when glass could lower the edge below 3.5:1.
pub(crate) fn backed_wash(plane: Hsla, wash: Hsla, focus: Hsla) -> Hsla {
    use crate::palette::{color, role, BACKDROP_LIMITS};
    use flea::theme::ratio;
    let base = color(plane);
    let plate = color(wash);
    let ink = color(focus);
    if BACKDROP_LIMITS
        .iter()
        .any(|&backdrop| ratio(ink, plate.over(base.over(backdrop)).quantized()) < 3.5)
    {
        role(plate.over(base).quantized())
    } else {
        wash
    }
}

pub(crate) fn paint_plate(bounds: Bounds<Pixels>, wash: Hsla, corner: f32, window: &mut Window) {
    let trailing = px(control_radius(corner, Radius::Standard));
    let radii = gpui::Corners {
        top_left: px(0.),
        bottom_left: px(0.),
        top_right: trailing,
        bottom_right: trailing,
    };
    window.paint_quad(fill(bounds, wash).corner_radii(radii));
}

pub(crate) fn input_label(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    focused: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .size_0()
        .role(gpui::Role::TextInput)
        .aria_label(label)
        .when(focused, |input| input.aria_active_descendant())
}

pub(crate) fn switch(colors: Colors, corner: f32, height: Pixels, on: bool) -> Div {
    let track = if on { colors.focus } else { colors.off };
    let thumb = if on {
        colors.on_accent
    } else {
        colors.off_thumb
    };
    div()
        .h(height)
        .w((height * 1.6).round())
        .flex_none()
        .flex()
        .items_center()
        .px(px(2.))
        .rounded(px(control_radius(corner, Radius::Standard)))
        .bg(track)
        .when(on, |track| track.justify_end())
        .child(
            div()
                .size(height - px(4.))
                .rounded(px(control_radius(corner, Radius::Small)))
                .bg(thumb),
        )
}

#[cfg(test)]
mod tests;
