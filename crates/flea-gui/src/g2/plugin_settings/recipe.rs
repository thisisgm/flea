//! Ring-free control recipes: the focused row's ground and leading edge, a choice's well and picked pill, a picked
//! swatch cell and the preview card's quiet ground. No recipe draws a border.
use super::seam::Tokens;
use crate::palette::{color, on_ground, role};
use flea::theme::{ensure_ratio, Color};
use gpui::Hsla;

/// The keyboard focus ground, foreground at 8% over the surface.
pub const FOCUS_GROUND: f32 = 0.08;
/// The focus edge's width beside the focused row, in pixels.
pub const FOCUS_EDGE: f32 = 2.;
/// What the focus edge clears against the focused ground and the resting surface.
const EDGE_CONTRAST: f64 = 3.;
/// Idle option labels clear this on the well; the picked label clears text contrast on the pill.
const IDLE_CONTRAST: f64 = 4.8;
const ON_CONTRAST: f64 = 4.5;
/// The pill's minimum lift from the well, a depth cue the label does not depend on.
const LIFT: f64 = 1.3;
/// How far a picked swatch cell steps toward the foreground before LIFT moves it further.
const CELL_STEP: f64 = 0.16;

/// A choice's colors, opaque so a translucent surface or the row's wash never tints them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Well {
    pub ground: Hsla,
    pub pill: Hsla,
    pub hover: Hsla,
    pub idle: Hsla,
    pub on: Hsla,
}

// The surface as painted, made opaque over the pane's own ground.
fn solid(tokens: &Tokens) -> Color {
    color(tokens.surface)
        .over(color(tokens.bg).alpha(1.))
        .alpha(1.)
        .quantized()
}

impl Tokens {
    pub fn focus_ground(&self) -> Hsla {
        self.fg.opacity(FOCUS_GROUND)
    }

    /// The focused ground as painted over the surface, for contrast.
    pub fn focus_ground_solid(&self) -> Color {
        color(self.focus_ground()).over(solid(self)).quantized()
    }

    /// The row's ground as painted, focused or at rest.
    pub fn row_ground(&self, focused: bool) -> Hsla {
        role(if focused {
            self.focus_ground_solid()
        } else {
            solid(self)
        })
    }

    /// The opaque focus edge: the accent, moved only as far as it must go to clear 3:1 on both grounds.
    pub fn focus_edge(&self) -> Hsla {
        let (ground, rest) = (self.focus_ground_solid(), solid(self));
        let accent = color(self.accent).over(rest).quantized();
        let mut edge = accent;
        for _ in 0..4 {
            edge = ensure_ratio(
                ensure_ratio(edge, ground, EDGE_CONTRAST),
                rest,
                EDGE_CONTRAST,
            );
        }
        role(edge)
    }

    /// A choice's well recessed into the surface and its picked pill lifted from the well.
    pub fn well(&self) -> Well {
        let surface = solid(self);
        let fg = color(self.fg).alpha(1.);
        let (ground, pill) = if surface.luminance() > 0.4 {
            // A light card: the pill is the card itself, in a well darkened until the pill stands out.
            let floor = surface.mix(fg, 0.1).quantized();
            (ensure_ratio(floor, surface, LIFT).quantized(), surface)
        } else {
            let floor = surface.mix(fg, 0.07).quantized();
            let pill = surface.mix(fg, 0.2).quantized();
            (floor, ensure_ratio(pill, floor, LIFT).quantized())
        };
        let idle = color(self.muted).over(ground).quantized();
        Well {
            ground: role(ground),
            pill: role(pill),
            hover: role(color(self.fg.opacity(0.04)).over(ground).quantized()),
            idle: on_ground(role(idle), ground, IDLE_CONTRAST),
            on: on_ground(role(fg), pill, ON_CONTRAST),
        }
    }

    /// A picked swatch cell's ground: the row's own ground stepped toward the foreground until it clears LIFT, so
    /// the pick reads on a light or dark card, at rest or under the focus ground, without any border.
    pub fn lifted(&self, ground: Hsla) -> Hsla {
        let ground = color(ground).alpha(1.).quantized();
        let step = ground.mix(color(self.fg).alpha(1.), CELL_STEP).quantized();
        role(ensure_ratio(step, ground, LIFT).quantized())
    }

    /// The preview card's ground: the boards' --track made opaque over the surface, a quiet step on any card.
    pub fn showcase(&self) -> Hsla {
        role(color(self.track()).over(solid(self)).quantized())
    }

    /// The preview caption's muted ink, lifted to text contrast against the card.
    pub fn showcase_ink(&self) -> Hsla {
        let ground = color(self.showcase()).quantized();
        let muted = color(self.muted).over(ground).quantized();
        on_ground(role(muted), ground, ON_CONTRAST)
    }
}

/// The outer and stepped corner radii for independent surfaces.
pub fn corners(radius: f32) -> (f32, f32) {
    if radius <= 0. {
        (0., 0.)
    } else {
        (radius, (radius - 3.).max(0.))
    }
}

pub(super) fn pill_radius(outer: f32, inset: f32) -> f32 {
    if outer <= 0. {
        0.
    } else {
        (outer - inset).max(2.).min(outer)
    }
}
