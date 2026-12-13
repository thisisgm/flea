use super::input::SELECTION;
use crate::palette::{color, Theme};
use flea::theme::ratio as contrast_ratio;
use gpui::Hsla;

// Leave headroom above AA for translucent compositor glass without washing out syntax.
const SELECTED_CONTRAST_TARGET: f32 = 6.2;
// Choose lighter ink below this relative luminance and darker ink at or above it.
const DARK_WASH_LUMINANCE: f32 = 0.20;
// Keep near-neutral roles neutral when their lightness changes.
const CHROMATIC_SATURATION_MIN: f32 = 0.35;
// Counter the loss of chroma as a chromatic ink approaches white or black.
const CHROMATIC_SATURATION_BOOST: f32 = 0.25;
// Leave some chroma at the brightest allowed adjusted ink.
const DARK_SELECTED_MAX_L: f32 = 0.95;
// Leave some chroma at the darkest allowed adjusted ink.
const LIGHT_SELECTED_MIN_L: f32 = 0.08;
// Resolve lightness within one 8-bit step while bounding per-run paint work.
const CONTRAST_SEARCH_STEPS: usize = 8;

pub(crate) fn selected_ink(ink: Hsla, theme: &Theme) -> Hsla {
    let wash = color(theme.surface).mix(color(theme.accent), SELECTION.into());
    let clears =
        |candidate| contrast_ratio(color(candidate), wash) >= f64::from(SELECTED_CONTRAST_TARGET);
    if clears(ink) {
        return ink;
    }

    let dark = wash.luminance() < f64::from(DARK_WASH_LUMINANCE);
    let s = if ink.s >= CHROMATIC_SATURATION_MIN {
        (ink.s + CHROMATIC_SATURATION_BOOST).min(1.0)
    } else {
        ink.s
    };
    let (mut lo, mut hi) = if dark {
        (ink.l.min(DARK_SELECTED_MAX_L), DARK_SELECTED_MAX_L)
    } else {
        (LIGHT_SELECTED_MIN_L, ink.l.max(LIGHT_SELECTED_MIN_L))
    };
    for _ in 0..CONTRAST_SEARCH_STEPS {
        let l = lo.midpoint(hi);
        if clears(Hsla { s, l, ..ink }) == dark {
            hi = l;
        } else {
            lo = l;
        }
    }
    let l = if dark { hi } else { lo };
    Hsla { s, l, ..ink }
}
