use super::{role, ParsedTheme, Theme};
use crate::{
    controls::ROW_FOCUS,
    list::{CURSOR_WASH, GREY_CURSOR, HOVER, NORMAL},
};
use flea::{
    desktop_theme::{Palette, ACCENT_RATIO, HIGH_CONTRAST_ACCENT_RATIO, TEXT_RATIO},
    theme::{ensure_ratio, ratio, Color},
};
use gpui::{Hsla, Rgba};

// Leave enough contrast for the thin anti-aliased strokes of small desktop labels.
const LIGHT_SECONDARY_RATIO: f64 = 5.0;

fn color(ink: Hsla) -> Color {
    let ink = Rgba::from(ink);
    Color::rgb(ink.r.into(), ink.g.into(), ink.b.into()).quantized()
}

impl Theme {
    // Only the contrast gates and tests resolve a desktop palette without shell files.
    #[cfg(test)]
    pub(crate) fn from_desktop_palette(palette: &Palette, omarchy: bool) -> (Self, ParsedTheme) {
        Self::from_desktop_palette_with_shell(palette, omarchy, "", "")
    }

    /// Shell marks land first so the desktop accent frame is fitted against the plate rows paint.
    pub(crate) fn from_desktop_palette_with_shell(
        palette: &Palette,
        omarchy: bool,
        theme_shell: &str,
        user_shell: &str,
    ) -> (Self, ParsedTheme) {
        let (theme, parsed) = if omarchy {
            Self::from_text_observed(&palette.text)
        } else {
            Self::parse_tokens(&palette.text)
        };
        let mut theme = theme.with_shell_marks(&palette.text, theme_shell, user_shell);
        if !omarchy && parsed.0 {
            theme.apply_desktop_roles(palette);
        }
        (theme, parsed)
    }

    fn apply_desktop_roles(&mut self, palette: &Palette) {
        self.high_contrast = palette.high_contrast;
        let view = color(self.background);
        let foreground = color(self.foreground);
        let surface = color(self.surface);
        let chrome = color(self.chrome());
        let header = view.mix(foreground, NORMAL.into()).quantized();
        let accent = color(self.accent);
        let light = view.luminance() > foreground.luminance();
        if light {
            let grounds = [
                view,
                surface,
                chrome,
                header,
                view.mix(foreground, HOVER.into()),
            ];
            let floor = if palette.gtk {
                TEXT_RATIO
            } else {
                LIGHT_SECONDARY_RATIO
            };
            self.muted = role(grounds.into_iter().fold(color(self.muted), |ink, ground| {
                ensure_ratio(ink, ground.quantized(), floor)
            }));
            self.muted_frame = self.muted;
            let muted = color(self.muted);
            let error = |ink, ground| {
                role(ensure_ratio(
                    color(ink),
                    ground,
                    TEXT_RATIO.max(ratio(muted, ground)),
                ))
            };
            self.error = error(self.error, view);
            self.error_on_surface = error(self.error_on_surface, surface);
        }
        let row = |ground: Color| ground.mix(foreground, ROW_FOCUS.into()).quantized();
        self.fit_semantic_names(view, &[surface, header, row(view), row(surface)]);
        if light || palette.gtk {
            self.metadata = self.muted;
            self.metadata_frame = self.muted;
            self.gutter = self.muted;
        }

        let accent_floor = if self.high_contrast {
            HIGH_CONTRAST_ACCENT_RATIO
        } else {
            ACCENT_RATIO
        };
        let focus = view.mix(accent, CURSOR_WASH.into());
        let cursor = view.mix(foreground, GREY_CURSOR.into());
        let marked = view.mix(color(self.marked), self.marked.a.into());
        self.accent_frame = role(
            [view, surface, chrome, header, focus, cursor, marked]
                .into_iter()
                .fold(accent, |ink, ground| {
                    ensure_ratio(ink, ground.quantized(), accent_floor)
                }),
        );
    }

    pub(crate) fn rule(&self, foreground: Hsla, opacity: f32) -> Hsla {
        if self.high_contrast {
            foreground
        } else {
            foreground.opacity(opacity)
        }
    }
}

// The header wash and mixed toolbar differ from the plain listing ground.
pub(crate) fn header_ink(background: Hsla, foreground: Hsla, metadata: Hsla, height: f32) -> Hsla {
    let ground = color(background).mix(color(foreground), NORMAL.into());
    const LARGE_HEADER_HEIGHT: f32 = 24.;
    let floor = if height < LARGE_HEADER_HEIGHT {
        SMALL_TEXT_RATIO
    } else {
        TEXT_RATIO
    };
    on_ground(metadata, ground.quantized(), floor)
}

// A tiny glyph may have no fully covered pixel after rasterization.
const SMALL_TEXT_RATIO: f64 = 5.6;
pub(crate) const CONTROL_RATIO: f64 = 3.5;

pub(crate) fn opaque_label(ground: Hsla, mut ink: Hsla) -> Hsla {
    ink.a = 1.;
    small_label(ground, ink)
}

pub(crate) fn small_label(ground: Hsla, ink: Hsla) -> Hsla {
    on_ground(ink, color(ground), SMALL_TEXT_RATIO)
}

pub(crate) fn control_ink(ground: Hsla, mark: Hsla) -> Hsla {
    on_ground(mark, color(ground), CONTROL_RATIO)
}

/// A control keeps the same ink when the pointer or keyboard lifts its row.
pub(crate) fn row_control(surface: Hsla, foreground: Hsla, mark: Hsla) -> Hsla {
    let lifted = color(surface).mix(color(foreground), HOVER.into());
    on_ground(
        control_ink(surface, mark),
        lifted.quantized(),
        CONTROL_RATIO,
    )
}

pub(crate) fn on_ground(ink: Hsla, ground: Color, minimum: f64) -> Hsla {
    let original = color(ink);
    let adjusted = ensure_ratio(original, ground, minimum);
    if original == adjusted {
        ink
    } else {
        role(adjusted)
    }
}
