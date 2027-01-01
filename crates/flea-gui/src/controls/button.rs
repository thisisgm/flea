use super::{control_radius, frame, Colors, Radius};
use flea::ui_logic_file_ops::card::ButtonState;
use gpui::{prelude::*, px, Div, FontWeight, Hsla, Pixels, Stateful};

pub(crate) use flea::ui_logic_file_ops::card::BUTTON_HEIGHT;
pub(crate) const BUTTON_PAD: f32 = 10.;

pub(crate) fn button_pad(scale: f32) -> f32 {
    (BUTTON_PAD * scale).round()
}

pub(crate) fn button_height(body: f32) -> f32 {
    (BUTTON_HEIGHT * body / 14.).round().max(super::HIT_MIN)
}

pub(crate) struct ButtonPaint {
    pub ground: Hsla,
    pub label: Hsla,
    border: Option<(Hsla, f32)>,
    hover: (Hsla, Hsla),
    press: (Hsla, Hsla),
}

pub(crate) fn button_paint(colors: Colors, state: ButtonState) -> ButtonPaint {
    let filled = state.primary || state.destructive;
    let [rest, hover, press, focus] = if state.disabled {
        [colors.fg.opacity(0.04); 4]
    } else if state.destructive && state.focused {
        let [rest, hover, press] = colors.urgent_solid;
        [rest, hover, press, rest]
    } else if state.primary && state.focused {
        let [rest, hover, press] = colors.primary;
        [rest, hover, press, rest]
    } else if filled {
        let [rest, hover, press] = if state.destructive {
            colors.urgent_tint
        } else {
            colors.primary_tint
        };
        [rest, hover, press, rest]
    } else if state.focused {
        let [rest, hover, press] = colors.secondary_focus;
        [rest, hover, press, rest]
    } else {
        colors.secondary
    };
    let ground = if state.pressed {
        press
    } else if state.hovered {
        hover
    } else if state.focused {
        focus
    } else {
        rest
    };
    let label = |fill| {
        use crate::palette::{color, on_ground};
        if state.disabled {
            colors.disabled_ink
        } else if state.destructive && state.focused {
            on_ground(colors.urgent_label, color(fill).quantized(), 4.61)
        } else if state.destructive {
            colors.urgent_label
        } else if state.primary && state.focused {
            on_ground(colors.on_accent, color(fill).quantized(), 4.61)
        } else if state.primary {
            on_ground(colors.primary_label, color(fill).quantized(), 4.61)
        } else {
            on_ground(colors.bright, color(fill).quantized(), 7.05)
        }
    };
    let border = (!state.disabled && !filled && !state.focused).then_some((colors.bezel, 1.));
    ButtonPaint {
        ground,
        label: label(ground),
        border,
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
    styled_button(base, corner, state, &paint)
}

pub(crate) fn secondary_plate(base: Stateful<Div>, colors: Colors, corner: f32) -> Stateful<Div> {
    secondary_plate_on_row(base, colors, corner, false, false)
}

pub(crate) fn secondary_plate_on_row(
    base: Stateful<Div>,
    colors: Colors,
    corner: f32,
    focused: bool,
    washed: bool,
) -> Stateful<Div> {
    let state = ButtonState {
        focused,
        ..ButtonState::default()
    };
    let mut paint = if !focused && washed {
        washed_secondary_paint(colors)
    } else {
        button_paint(colors, state)
    };
    paint.border = None;
    styled_button(base, corner, state, &paint)
}

pub(crate) fn washed_secondary_paint(colors: Colors) -> ButtonPaint {
    use crate::palette::{color, on_ground};
    let [rest, hover, press] = colors.secondary_washed;
    let label = |fill| on_ground(colors.bright, color(fill).quantized(), 7.05);
    ButtonPaint {
        ground: rest,
        label: label(rest),
        border: None,
        hover: (hover, label(hover)),
        press: (press, label(press)),
    }
}

fn styled_button(
    base: Stateful<Div>,
    corner: f32,
    state: ButtonState,
    paint: &ButtonPaint,
) -> Stateful<Div> {
    button_fill(base, corner, state, paint).when(!state.disabled, |base| {
        let (hover_fill, hover_ink) = paint.hover;
        let (press_fill, press_ink) = paint.press;
        base.hover(move |style| style.bg(hover_fill).text_color(hover_ink))
            .active(move |style| style.bg(press_fill).text_color(press_ink))
    })
}

pub(crate) fn button_frame(paint: &ButtonPaint, corner: f32) -> Option<Div> {
    let (ink, width, radius, outset) = paint.frame(corner)?;
    Some(frame(ink, width, radius, outset))
}

impl ButtonPaint {
    pub fn frame(&self, corner: f32) -> Option<(Hsla, f32, f32, f32)> {
        let (ink, width) = self.border?;
        Some((ink, width, control_radius(corner, Radius::Standard), 0.))
    }
}

pub(crate) fn control_label_lift(body: Pixels) -> Pixels {
    // The centered line box leaves the cap ink 1 px low at the 14 px body size.
    px(((f32::from(body) - 12.) / 2.).clamp(0., 1.))
}

pub(crate) fn center_control_label<E: Styled>(label: E, body: Pixels) -> E {
    label.pb(control_label_lift(body) * 2.)
}

pub(crate) fn button_fill(
    base: Stateful<Div>,
    corner: f32,
    state: ButtonState,
    paint: &ButtonPaint,
) -> Stateful<Div> {
    let filled = state.primary || state.destructive;
    let rounding = px(control_radius(corner, Radius::Standard));
    base.relative()
        .rounded(rounding)
        .justify_center()
        .when(filled, |base| base.font_weight(FontWeight::SEMIBOLD))
        .bg(paint.ground)
        .text_color(paint.label)
        .children(button_frame(paint, corner))
}
