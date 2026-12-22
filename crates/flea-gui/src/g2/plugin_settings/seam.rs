//! What the Plugins section needs from units joined later: the backend line, the theme roles and the Settings host.
use gpui::Hsla;

// Keep a small margin for quantization and glyph rasterization at the 5:1 rendered floor.
const SECONDARY_CONTRAST: f64 = 5.55;

/// Sends one plugins request line to the backend; replies come back through PluginsPane::receive.
pub trait PluginsWire {
    fn send(&self, line: String) -> Result<(), String>;
}

/// The Settings rail row this section registers with st1's host: its catalog key and its plug mark, cut in the Omarchy edge.
pub const SECTION: (&str, &str) = ("plugins.title", "plug");

/// What a key or click asks of the Settings host rather than of the section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// Esc on the installed list: the host closes Settings as for any section.
    Close,
    /// A pinned shelf entry: the host opens it.
    Open(String),
    /// The Pinned heading's Pin This Folder: the host pins the focused pane's folder.
    PinFolder,
    /// AirDrop's Receiving: on turns the radio on for ten minutes, receiving into the folder named.
    AirdropReceiving(&'static str, String),
    /// AirDrop's Save received files to: the host opens Flea's folder chooser at the folder named.
    AirdropFolder(String),
    Flux(flea::ui_logic_plugin_settings::flux::Command),
}

/// The palette roles the boards name; filled from Omarchy's theme by the host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub(crate) controls: crate::controls::Colors,
    pub bg: Hsla,
    pub surface: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub muted_frame: Hsla,
    pub accent: Hsla,
    pub accent_frame: Hsla,
    pub error: Hsla,
}

impl Tokens {
    /// Reads the shared palette roles and retains the inherited surface ground.
    pub fn interim(palette: &crate::list::Palette) -> Self {
        Self {
            bg: palette.background,
            controls: palette.controls,
            surface: palette.background,
            fg: palette.foreground,
            muted: palette.muted,
            muted_frame: palette.muted_frame,
            accent: palette.accent,
            accent_frame: palette.accent_frame,
            error: palette.error,
        }
    }

    /// HIG plugin-add and plugin-git-page draw the pane inside the Settings .card, on --surface.
    pub fn on_surface(palette: &crate::list::Palette, theme: crate::palette::Theme) -> Self {
        let frame = |mark| crate::palette::row_control(theme.surface, palette.foreground, mark);
        let mut tokens = Self {
            controls: crate::controls::Colors::for_theme(theme, theme.surface, palette.foreground),
            surface: theme.surface,
            muted_frame: frame(palette.muted_frame),
            accent_frame: frame(palette.accent_frame),
            error: palette.error_on_surface,
            ..Self::interim(palette)
        };
        let color = crate::palette::color;
        let ground = color(tokens.row_ground(false));
        let hover = color(tokens.hover()).over(ground).quantized();
        for ground in [ground, hover] {
            tokens.muted = crate::palette::on_ground(tokens.muted, ground, SECONDARY_CONTRAST);
        }
        tokens
    }

    /// The boards' --frame.
    pub fn frame(&self) -> Hsla {
        self.muted_frame
    }

    /// Muted inks lifted to stay legible on the keyboard cursor's focus ground over the surface.
    pub fn focused_row(self) -> Self {
        use crate::g2::settings_pages::seams::FOCUSED_FRAME_CONTRAST;
        use crate::palette::on_ground;
        let ground = self.focus_ground_solid();
        let lift = |ink, floor| on_ground(ink, ground, floor);
        Self {
            fg: self.controls.bright,
            muted_frame: lift(self.muted_frame, FOCUSED_FRAME_CONTRAST),
            muted: lift(self.muted, SECONDARY_CONTRAST),
            ..self
        }
    }

    /// The boards' --rule, muted frame at 40%.
    pub fn rule(&self) -> Hsla {
        self.muted_frame.opacity(0.4)
    }

    /// The shared 4% neutral pointer wash.
    pub fn hover(&self) -> Hsla {
        self.controls.fg.opacity(crate::controls::ROW_HOVER)
    }

    /// The boards' --wash14, accent at 14%, behind the default button.
    pub fn wash14(&self) -> Hsla {
        self.accent.opacity(0.14)
    }

    /// The boards' --track, foreground at 6%.
    pub fn track(&self) -> Hsla {
        self.fg.opacity(0.06)
    }
}

#[cfg(test)]
impl super::view::PluginsPane {
    pub(crate) fn tokens(&self) -> Tokens {
        self.tokens
    }
}
