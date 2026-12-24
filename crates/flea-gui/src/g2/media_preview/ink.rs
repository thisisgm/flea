//! The media surface's roles and sizes, one place to swap for the theme tokens when they land.
use crate::list::{Palette, Typeface};
use gpui::{Hsla, TextStyle};

/// Board roles: --bg, --surface, --fg, --muted, --muted-frame, --accent-frame, --hair and --error.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MediaInk {
    pub background: Hsla,
    /// The opaque ground every ink here is fitted on; on glass, the strip over its least favourable backdrop.
    pub surface: Hsla,
    /// The strip's own fill, translucent on glass.
    pub well: Hsla,
    pub foreground: Hsla,
    pub muted: Hsla,
    pub muted_frame: Hsla,
    pub accent_frame: Hsla,
    pub volume: ([Hsla; 3], [Hsla; 3]),
    pub hair: Hsla,
    pub error: Hsla,
}

// The board's hair is the foreground at 12%.
const HAIR: f32 = 0.12;

impl MediaInk {
    /// The window's roles: on glass the text inks are the lifted ones and the strip lets the backdrop through.
    pub fn for_window(window: &gpui::Window, cx: &gpui::App) -> Self {
        use crate::palette::{color, role, Theme};
        use crate::window::glass::producers::{self, Producer};

        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let ink = Self::inherited(&window.text_style(), theme);
        let own = ink.background == theme.background && ink.foreground == theme.foreground;
        let well = producers::color(Producer::Status, theme.surface, window, cx);
        if !own || well.a == 1. || producers::chrome_theme(window, cx) == theme {
            return ink;
        }
        let palette = Palette::inherited(&window.text_style(), theme).text_inks(window, cx);
        let [dark, light] =
            crate::palette::BLURRED_LIMITS.map(|backdrop| color(well).over(backdrop).quantized());
        let lighter = color(palette.foreground).luminance() > color(theme.surface).luminance();
        let surface = role(if lighter { light } else { dark });
        Self {
            surface,
            well,
            foreground: palette.foreground,
            muted: palette.muted,
            muted_frame: palette.muted_frame,
            volume: crate::palette::controls::volume_track(
                surface,
                ink.accent_frame,
                palette.foreground,
            ),
            hair: palette.foreground.opacity(HAIR),
            error: palette.error,
            ..ink
        }
    }

    /// Interim roles from the list's inherited palette until the theme tokens land.
    fn inherited(style: &TextStyle, theme: crate::palette::Theme) -> Self {
        let palette = Palette::inherited(style, theme);
        Self {
            background: palette.background,
            // MediaStrip's well is Theme.color.surface, the card ground, never the pane's (EY-429, EY-436).
            surface: theme.surface,
            well: theme.surface,
            foreground: palette.foreground,
            muted: palette.muted,
            muted_frame: palette.muted_frame,
            accent_frame: palette.accent_frame,
            volume: crate::palette::controls::volume_track(
                theme.surface,
                palette.accent_frame,
                palette.foreground,
            ),
            hair: palette.foreground.opacity(HAIR),
            error: palette.error,
        }
    }
}

#[cfg(test)]
impl MediaInk {
    /// The solid roles alone, for a painter tested without a themed window.
    pub fn solid(style: &TextStyle, theme: crate::palette::Theme) -> Self {
        Self::inherited(style, theme)
    }
}

/// The theme's small body size, one under body as the text size moves: 13 at 14, 11 at 12.
pub fn body_small(typeface: &Typeface) -> f32 {
    f32::from(typeface.body) - 1.
}

/// Board sizes in pixels: ql-video.html, ql-audio.html and cols-preview-video.html.
pub mod size {
    /// Strip height, the chrome height.
    pub const STRIP: f32 = crate::list::Metrics::BAR_HEIGHT;
    /// Gap between strip parts and the strip's side padding plus frame.
    pub const GAP: f32 = 9.;
    /// A control slot's width, the minimum hit size.
    pub const SLOT: f32 = 24.;
    /// Line heights the audio pane sets for name and facts, at body 14 and caption 12.
    pub const BODY_LINE: f32 = 18.;
    pub const CAPTION_LINE: f32 = 16.;
    /// The poster and audio marks.
    pub const STATE_MARK: f32 = 40.;
    /// Gap between the audio mark and its text.
    pub const AUDIO_GAP: f32 = 14.;
    /// The row padding either side of the audio pane.
    pub const ROW_PAD: f32 = 14.;
    /// The audio pane's text column on the 902 card.
    pub const AUDIO_TEXT: f32 = 820.;
    /// Track and frame thickness.
    pub const TRACK: f32 = 2.;
    pub const HAIRLINE: f32 = 1.;
}

#[cfg(test)]
#[path = "ink_tests.rs"]
mod tests;
