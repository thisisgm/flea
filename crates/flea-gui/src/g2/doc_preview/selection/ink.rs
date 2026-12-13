use super::input::SELECTION;
use crate::palette::{color, Theme};
use flea::theme::ratio as contrast_ratio;
use gpui::Hsla;

// Leave headroom above AA for translucent compositor glass without washing out syntax.
const SELECTED_CONTRAST_TARGET: f32 = 6.2;
// Choose lighter ink below this relative luminance and darker ink at or above it.
const DARK_WASH_LUMINANCE: f64 = 0.179;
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
    let contrast = |candidate| contrast_ratio(color(candidate), wash);
    let original_contrast = contrast(ink);
    let target = f64::from(SELECTED_CONTRAST_TARGET);
    if original_contrast >= target {
        return ink;
    }

    let dark = wash.luminance() < DARK_WASH_LUMINANCE;
    if (dark && ink.l >= DARK_SELECTED_MAX_L) || (!dark && ink.l <= LIGHT_SELECTED_MIN_L) {
        return ink;
    }

    let s = if ink.s >= CHROMATIC_SATURATION_MIN {
        (ink.s + CHROMATIC_SATURATION_BOOST).min(1.0)
    } else {
        ink.s
    };
    let (mut lo, mut hi) = if dark {
        (ink.l, DARK_SELECTED_MAX_L)
    } else {
        (LIGHT_SELECTED_MIN_L, ink.l)
    };
    for _ in 0..CONTRAST_SEARCH_STEPS {
        let l = lo.midpoint(hi);
        if (contrast(Hsla { s, l, ..ink }) >= target) == dark {
            hi = l;
        } else {
            lo = l;
        }
    }
    let l = if dark { hi } else { lo };
    let candidate = Hsla { s, l, ..ink };
    if contrast(candidate) > original_contrast {
        candidate
    } else {
        ink
    }
}
