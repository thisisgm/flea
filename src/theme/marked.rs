//! The marked rows' plate and ink: shell controls first, then the palette's selection pair, then the accent.
use super::{color::HUE_SATURATION_FLOOR, ratio, Color, Theme};

/// Accent wash for marked rows, kept richer than the focused cursor's 0.18 accent wash.
pub const MARKED_ACCENT_ALPHA: f64 = 0.30;
/// Foreground wash for marked rows when the accent carries no hue.
pub const MARKED_FOREGROUND_ALPHA: f64 = 0.35;
const NAME_CONTRAST: f64 = 4.5;
// Never thin a lowered accent wash to the focused cursor's 0.18.
const ACCENT_FLOOR: i32 = 22;
const PALETTE_FLOOR: i32 = 30;
// Washes step in whole percent, starting opaque for a palette plate.
const OPAQUE_PERCENT: i32 = 100;
const PERCENT_SCALE: f64 = 100.0;

/// The marked plate, and the palette's own selected ink when it reads on that plate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marked {
    pub fill: Color,
    pub ink: Option<Color>,
}

impl Theme {
    /// Resolve the marked plate against the accent the caller paints its cursor with.
    pub fn marked(&self, accent: Color) -> Marked {
        let background = self.colors.background;
        let foreground = self.colors.foreground;
        if self.shell_sets_selection() {
            let fill = self.fills.get("markedPlate").copied();
            let fill = fill.unwrap_or(foreground.alpha(MARKED_FOREGROUND_ALPHA));
            return Marked { fill, ink: None };
        }
        if let Some(&plate) = self.palette.get("selection_background") {
            let ink = self
                .palette
                .get("selection_foreground")
                .copied()
                .filter(|&ink| ratio(ink, plate) >= NAME_CONTRAST);
            if ink.is_some() || ratio(foreground, plate) >= NAME_CONTRAST {
                return Marked { fill: plate, ink };
            }
            let fill = thinned(plate, OPAQUE_PERCENT, PALETTE_FLOOR, foreground, background);
            return Marked { fill, ink: None };
        }
        if accent.qcolor_saturation() > HUE_SATURATION_FLOOR {
            let start = (MARKED_ACCENT_ALPHA * PERCENT_SCALE).round() as i32;
            let fill = thinned(accent, start, ACCENT_FLOOR, foreground, background);
            return Marked { fill, ink: None };
        }
        let fill = foreground.alpha(MARKED_FOREGROUND_ALPHA);
        Marked { fill, ink: None }
    }

    /// Whether either shell.toml names the selection colour or its fill alpha.
    pub fn shell_sets_selection(&self) -> bool {
        ["controls", "style"].iter().any(|section| {
            ["selection-color", "selection-fill-alpha"]
                .iter()
                .any(|key| {
                    self.values
                        .get(&format!("{section}.{key}"))
                        .is_some_and(|value| !value.trim().is_empty())
                })
        })
    }
}

// Lower the wash in whole percent until the foreground reads on it, as markedPlate does.
fn thinned(plate: Color, start: i32, floor: i32, ink: Color, ground: Color) -> Color {
    let wash = |alpha: i32| plate.alpha(f64::from(alpha) / PERCENT_SCALE);
    let mut alpha = start;
    while alpha > floor && ratio(ink, wash(alpha).over(ground).quantized()) < NAME_CONTRAST {
        alpha -= 1;
    }
    wash(alpha)
}

#[cfg(test)]
#[path = "marked_tests.rs"]
mod tests;
