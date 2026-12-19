//! The shared fill, edge and corner recipes for keyboard controls.
pub(crate) use crate::palette::controls::{Colors, CURSOR, MARK, ROW_FOCUS, ROW_HOVER};

use flea::ui_logic_file_ops::card::ButtonState;
use gpui::{
    canvas, div, fill, prelude::*, px, Bounds, Div, FontWeight, Hsla, Pixels, Stateful, Window,
};

pub(crate) const EDGE: f32 = 2.;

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
    focus_row(field, colors, corner, focused).bg(fill)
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
    button
        .rounded(px(radius(corner, 5.)))
        .text_color(ink)
        .hover(move |style| style.bg(hover_fill).text_color(hover_ink))
}

pub(crate) fn checkbox_fill(colors: Colors, checked: bool) -> Hsla {
    colors.focus.opacity(if checked { 1. } else { 0. })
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
    hover: (Hsla, Hsla),
    press: (Hsla, Hsla),
}

pub(crate) fn button_paint(colors: Colors, state: ButtonState) -> ButtonPaint {
    let focused = state.focused && !state.disabled;
    let [rest, hover, press, focus] = if state.destructive {
        [
            colors.urgent.opacity(0.20),
            colors.urgent.opacity(0.24),
            colors.urgent.opacity(0.28),
            colors.urgent,
        ]
    } else if state.disabled {
        [colors.fg.opacity(0.04); 4]
    } else if state.primary {
        let [rest, hover, press] = colors.primary;
        [rest, hover, press, colors.focus]
    } else {
        colors.secondary
    };
    let ground = if focused {
        focus
    } else if state.pressed {
        press
    } else if state.hovered {
        hover
    } else {
        rest
    };
    let label = |fill| {
        use crate::palette::{color, on_ground};
        if state.destructive {
            if focused {
                colors.on_urgent
            } else {
                colors.urgent_label
            }
        } else if state.disabled {
            colors.fg
        } else if focused && state.primary {
            colors.on_accent
        } else {
            on_ground(colors.bright, color(fill).quantized(), 4.6)
        }
    };
    let ink = label(ground);
    ButtonPaint {
        ground,
        label: ink,
        edge: (focused && !state.primary && !state.destructive).then_some(ink),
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
    button_fill(base, corner, state, &paint).when(!state.disabled && !state.focused, |base| {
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

pub(crate) struct SegmentedTrack {
    pub colors: Colors,
    pub corner: f32,
}

impl SegmentedTrack {
    pub fn well(&self) -> Div {
        div()
            .flex()
            .min_w_0()
            .items_center()
            .p(px(3.))
            .gap(px(2.))
            .rounded(px(self.corner))
            .bg(self.colors.well)
    }

    pub fn option(&self, option: Stateful<Div>, selected: bool, enabled: bool) -> Stateful<Div> {
        let colors = self.colors;
        option
            .flex()
            .items_center()
            .justify_center()
            .py(px(3.))
            .px(px(9.))
            .rounded(px((self.corner - 3.).max(0.)))
            .when(selected, |option| {
                option.bg(colors.pill).text_color(colors.pill_ink)
            })
            .when(!selected, |option| option.text_color(colors.idle))
            .when(!selected && enabled, |option| {
                option.hover(move |style| style.bg(colors.hover_fill).text_color(colors.hover_ink))
            })
    }
}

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

// Give a row a local backing when glass could lower the edge below 3:1.
pub(crate) fn backed_wash(plane: Hsla, wash: Hsla, focus: Hsla) -> Hsla {
    use crate::palette::{color, role, BACKDROP_LIMITS};
    use flea::theme::ratio;
    let base = color(plane);
    let plate = color(wash);
    let ink = color(focus);
    if BACKDROP_LIMITS
        .iter()
        .any(|&backdrop| ratio(ink, plate.over(base.over(backdrop)).quantized()) < 3.)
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
