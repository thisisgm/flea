//! The shared fill, edge and corner recipes for keyboard controls.
pub(crate) use crate::palette::controls::{Colors, CURSOR, MARK, ROW_FOCUS, ROW_HOVER};

use flea::ui_logic_file_ops::card::ButtonState;
use gpui::{
    canvas, div, fill, prelude::*, px, Bounds, Div, FontWeight, Hsla, Pixels, Stateful, Window,
};

pub(crate) const THUMB: f32 = 0.72;
pub(crate) const THUMB_HOVER: f32 = 0.82;
pub(crate) const THUMB_PRESS: f32 = 0.92;
pub(crate) const EDGE: f32 = 2.;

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

pub(crate) fn radius(compositor: f32, rounded: f32) -> f32 {
    if compositor > 0. {
        rounded
    } else {
        0.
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
    let fill = match (active, refused) {
        (true, true) => colors.field_error_focus,
        (false, true) => colors.field_error,
        (true, false) => colors.field_focus,
        (false, false) => colors.field,
    };
    window.paint_quad(gpui::quad(
        bounds,
        px(corner / 2.),
        fill,
        px(1.),
        colors.field_border(active),
        gpui::BorderStyle::Solid,
    ));
    if active {
        paint_edge(bounds, colors.focus, window);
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
    let row = row.relative().rounded_r(px(radius(corner, 5.)));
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
    let fill = if focused {
        colors.field_focus
    } else {
        colors.field
    };
    let field = field.child(bezel(colors.field_border(focused), corner));
    focus_row(field, colors, corner, focused).bg(fill)
}

pub(crate) fn bezel(ink: Hsla, corner: f32) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded_r(px(radius(corner, 5.)))
        .border_1()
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
        .rounded(px(radius(corner, 5.)))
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
    div()
        .size(size)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius(corner, 3.)))
        .bg(checkbox_fill(colors, filled))
        .when(!filled, |shape| shape.border_2().border_color(colors.off))
}

pub(crate) struct ButtonPaint {
    pub ground: Hsla,
    pub label: Hsla,
    pub edge: Option<Hsla>,
    pub bezel: Option<Hsla>,
    hover: (Hsla, Hsla),
    press: (Hsla, Hsla),
}

pub(crate) fn button_paint(colors: Colors, state: ButtonState) -> ButtonPaint {
    let focused = state.focused && !state.disabled;
    let [rest, hover, press, focus] = if state.disabled {
        [colors.fg.opacity(0.04); 4]
    } else if state.destructive {
        [0.20, 0.24, 0.28, 0.20].map(|alpha| colors.urgent.opacity(alpha))
    } else if state.primary {
        let [rest, hover, press] = colors.primary;
        [rest, hover, press, colors.focus]
    } else {
        colors.secondary
    };
    let ground = if state.pressed {
        press
    } else if state.hovered {
        hover
    } else if focused {
        focus
    } else {
        rest
    };
    let label = |fill| {
        use crate::palette::{color, on_ground};
        if state.disabled {
            colors.fg
        } else if state.destructive {
            colors.urgent_label
        } else if state.primary {
            on_ground(colors.on_accent, color(fill).quantized(), 4.61)
        } else {
            on_ground(colors.bright, color(fill).quantized(), 7.05)
        }
    };
    let ink = label(ground);
    let edge = focused.then_some(if state.primary || state.destructive {
        ink
    } else {
        colors.focus
    });
    ButtonPaint {
        ground,
        label: ink,
        edge,
        bezel: (!state.disabled && !state.primary && !state.destructive).then_some(colors.bezel),
        hover: (hover, label(hover)),
        press: (press, label(press)),
    }
}

pub(crate) fn dialog_button(
    base: Stateful<Div>,
    colors: Colors,
    corner: f32,
    state: ButtonState,
) -> Stateful<Div> {
    let paint = button_paint(colors, state);
    button_fill(base, corner, state, &paint).when(!state.disabled, |base| {
        let (hover_fill, hover_ink) = paint.hover;
        let (press_fill, press_ink) = paint.press;
        base.hover(move |style| style.bg(hover_fill).text_color(hover_ink))
            .active(move |style| style.bg(press_fill).text_color(press_ink))
    })
}

pub(crate) fn button_fill(
    base: Stateful<Div>,
    corner: f32,
    state: ButtonState,
    paint: &ButtonPaint,
) -> Stateful<Div> {
    let primary = state.primary;
    let base = base.when_some(paint.bezel, |base, ink| base.child(bezel(ink, corner)));
    let corner = px(radius(corner, 5.));
    base.relative()
        .rounded_r(corner)
        .when(primary || state.destructive, |base| base.rounded_l(corner))
        .when(primary || state.destructive, |base| {
            base.font_weight(FontWeight::SEMIBOLD)
        })
        .bg(paint.ground)
        .text_color(paint.label)
        .when_some(paint.edge, |base, ink| base.child(edge(ink)))
        .when(state.disabled, |base| base.opacity(0.55))
}

mod segments;
mod slider;
pub(crate) use segments::SegmentedTrack;
pub(crate) use slider::paint_slider;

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
    let trailing = px(radius(corner, 5.));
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
        .rounded(px(radius(corner, 5.)))
        .bg(track)
        .when(on, |track| track.justify_end())
        .child(
            div()
                .size(height - px(4.))
                .rounded(px(radius(corner, 3.)))
                .bg(thumb),
        )
}

#[test]
fn centered_icon_origins_snap_at_both_body_sizes() {
    for scale in [1., 1.25, 1.5, 2.] {
        let mut cx = crate::list::bench::real_cx();
        let handle = cx.add_window(|_, _| gpui::Empty);
        cx.update_window(handle.into(), |_, window, _| {
            window.set_scale_factor(scale);
            for body in [14., 20.] {
                for (slot, glyph) in [(37., 18.), (29., 16.), (19., 18.), (31., 19.)] {
                    let size = px(glyph * body / 14.);
                    let offset = px((slot - glyph) * body / 28.);
                    let bounds = Bounds::new(gpui::point(offset, offset), gpui::size(size, size));
                    let aligned = snapped(bounds, window);
                    assert_eq!(aligned.size, bounds.size);
                    for axis in [aligned.origin.x, aligned.origin.y] {
                        let device = f32::from(axis) * scale;
                        assert!((device - device.round()).abs() < 0.001);
                        assert!((device - f32::from(offset) * scale).abs() <= 0.501);
                    }
                }
            }
        })
        .unwrap();
    }
}
