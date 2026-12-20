//! Ring-free control recipes: the focused row's ground and leading edge, a choice's well and picked pill, a picked
//! swatch cell and the preview card's quiet ground. No recipe draws a border.
use super::seam::Tokens;
use crate::palette::{color, on_ground, role};
use flea::theme::{ensure_ratio, Color};
use gpui::Hsla;

const ON_CONTRAST: f64 = 4.5;
const LIFT: f64 = 3.55;
/// How far a picked swatch cell steps toward the foreground before LIFT moves it further.
const CELL_STEP: f64 = 0.16;

// The surface as painted, made opaque over the pane's own ground.
fn solid(tokens: &Tokens) -> Color {
    color(tokens.surface)
        .over(color(tokens.bg).alpha(1.))
        .alpha(1.)
        .quantized()
}

impl Tokens {
    pub fn focus_ground(&self) -> Hsla {
        crate::controls::row_wash(self.controls, true, false)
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
