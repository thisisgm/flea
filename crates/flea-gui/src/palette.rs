pub use crate::window::glass::Inputs as GlassInputs;
use flea::colours;
use flea::ui_logic_rail_places::tagtheme::tag_theme_filled;
use gpui::{Global, Hsla, Rgba};

const DEFAULT_ACCENT: u32 = 0x7aa2f7;

#[cfg(test)]
mod consumer_tests;
#[cfg(test)]
mod control_tests;
#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod tag_hue_tests;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub glass: GlassInputs,
    /// The desktop portal requests stronger structural separators and selection contrast.
    pub high_contrast: bool,
    pub background: Hsla,
    pub foreground: Hsla,
    pub foreground_bright: Hsla,
    pub surface: Hsla,
    pub accent: Hsla,
    pub accent_frame: Hsla,
    /// The marked rows' plate, from shell controls, the palette's selection pair or the accent.
    pub marked: Hsla,
    /// The palette's selection_foreground when it reads on the marked plate.
    pub marked_ink: Option<Hsla>,
    /// Shell controls or the palette's selection pair resolved the marked plate.
    pub selection_overridden: bool,
    /// ThemeColors.qml's muted, metadata, frame, link, program and error inks, resolved by the shared theme core.
    pub muted: Hsla,
    pub metadata: Hsla,
    pub metadata_frame: Hsla,
    pub muted_frame: Hsla,
    pub symlink: Hsla,
    pub executable: Hsla,
    pub error: Hsla,
    pub error_on_surface: Hsla,
    /// The code reply's roles 1 to 6, each the theme's own colour lifted to 4.5:1 (ui/js/CodeRuns.js inks).
    pub code_inks: [Hsla; 6],
    /// The seven solid tag swatches on the listing ground, resolved once per theme load.
    pub tag_listing_inks: [Hsla; 7],
    /// The shared tag palette's seven surface swatches, resolved once per theme load.
    pub tag_menu_inks: [Hsla; 7],
    /// The line numbers' ink, the metadata role lifted to 4.5:1 on both grounds.
    pub gutter: Hsla,
    /// The theme's own red, unlifted (Commons.Color.urgent: red or color1, last in source order), for inherited grounds.
    pub urgent: Hsla,
}

/// The floored inks a pane draws with, from the window theme or from an inherited ground and ink.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roles {
    pub muted: Hsla,
    pub muted_frame: Hsla,
    pub metadata: Hsla,
    pub metadata_frame: Hsla,
    pub symlink: Hsla,
    pub executable: Hsla,
    pub error: Hsla,
    pub error_on_surface: Hsla,
}

impl Roles {
    fn from_core(core: &flea::theme::ThemeColors) -> Self {
        Self {
            muted: role(core.muted),
            muted_frame: role(core.mutedFrame),
            metadata: role(core.metadata),
            metadata_frame: role(core.metadataFrame),
            symlink: role(core.symlink),
            executable: role(core.executable),
            error: role(core.error),
            error_on_surface: role(core.errorOnSurface),
        }
    }

    /// Explicit inherited colours keep their own ground and ink and take the same floors on that ground.
    pub fn for_inherited(background: Hsla, foreground: Hsla, urgent: Hsla) -> Self {
        // A frame repaints with the last ground and ink, so only a theme change resolves again.
        if let Some((key, roles)) = INHERITED.get()
            && key == (background, foreground, urgent)
        {
            return roles;
        }
        let opaque = |colour: Hsla| crate::ipc::rows::colour(Hsla { a: 1., ..colour });
        let (bg, fg, red) = (opaque(background), opaque(foreground), opaque(urgent));
        let text =
            format!("background='{bg}'\nforeground='{fg}'\ndark_background='{bg}'\ncolor1='{red}'");
        let roles =
            Self::from_core(&flea::theme::Theme::resolve(&text, "", "", None, "monospace").colors);
        INHERITED.set(Some(((background, foreground, urgent), roles)));
        #[cfg(test)]
        INHERITED_RESOLVES.set(INHERITED_RESOLVES.get() + 1);
        roles
    }
}

type Inherited = Option<((Hsla, Hsla, Hsla), Roles)>;
thread_local! {
    static INHERITED: std::cell::Cell<Inherited> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
thread_local! {
    pub(crate) static INHERITED_RESOLVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Drops the cached inherited roles and zeroes the resolve count, so a test counts only its own resolves.
#[cfg(test)]
pub(crate) fn forget_inherited() {
    INHERITED.set(None);
    INHERITED_RESOLVES.set(0);
}

pub(crate) fn color(ink: Hsla) -> flea::theme::Color {
    let ink = Rgba::from(ink);
    flea::theme::Color::rgb(ink.r.into(), ink.g.into(), ink.b.into()).alpha(ink.a.into())
}

// Extremes of the desktop visible behind a translucent listing.
pub(crate) const BACKDROP_LIMITS: [flea::theme::Color; 2] =
    [flea::theme::Color::BLACK, flea::theme::Color::WHITE];
/// The compositor blur dims a white desktop to this grey before a pane's fill lands on it.
pub(crate) const BLURRED_LIMITS: [flea::theme::Color; 2] = {
    const DIMMED: f64 = 191. / 255.;
    [
        flea::theme::Color::BLACK,
        flea::theme::Color::rgb(DIMMED, DIMMED, DIMMED),
    ]
};

pub(crate) const NAME_CONTRAST: f64 = 4.5;
pub(crate) const HIDDEN_NAME_STRENGTH: f64 = 0.65;

/// Resolve an opaque ink so the contrast floor applies to the actual text colour.
pub(crate) fn hidden_name_ink(muted: Hsla, ground: Hsla) -> Hsla {
    let key = (muted, ground);
    if let Some((cached, ink)) = HIDDEN_NAME.get()
        && cached == key
    {
        return ink;
    }
    let ground = color(ground).quantized();
    let faded = color(muted)
        .alpha(HIDDEN_NAME_STRENGTH)
        .over(ground)
        .quantized();
    let ink = role(flea::theme::ensure_ratio(faded, ground, NAME_CONTRAST));
    HIDDEN_NAME.set(Some((key, ink)));
    ink
}

type HiddenName = Option<((Hsla, Hsla), Hsla)>;
thread_local! {
    static HIDDEN_NAME: std::cell::Cell<HiddenName> = const { std::cell::Cell::new(None) };
}

pub(crate) fn role(color: flea::theme::Color) -> Hsla {
    Rgba {
        r: color.r as f32,
        g: color.g as f32,
        b: color.b as f32,
        a: color.a as f32,
    }
    .into()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ParsedTheme(pub bool);

impl Global for ParsedTheme {}

pub(crate) mod controls;
mod defaults;
mod desktop;
mod mount;
mod selection;
pub(crate) use desktop::{
    control_ink, header_ink, on_ground, opaque_label, row_control, small_label,
};
pub(crate) use mount::mount_inks;
#[cfg(test)]
pub(crate) use mount::MOUNT_FITS;
#[cfg(test)]
pub(crate) use selection::TARGET as SELECTION_CONTRAST_TARGET;
pub(crate) use selection::{RowIcons, Selection};

/// The requested output-image background, independent of the window theme.
pub(crate) fn output_background(
    background: flea::ui_logic_print_convert::composition::Background,
) -> Option<Hsla> {
    use flea::ui_logic_print_convert::composition::Background;
    match background {
        Background::Transparent => None,
        Background::White => Some(Hsla::white()),
        Background::Black => Some(Hsla::black()),
    }
}

impl Theme {
    pub fn load() -> (Self, ParsedTheme) {
        let path = std::env::var("HOME").unwrap_or_default()
            + "/.local/state/omarchy/current/theme/colors.toml";
        Self::from_text_observed(&std::fs::read_to_string(path).unwrap_or_default())
    }

    // Sample input: color0='#101315' or background = "#101315", one key=value per line.
    pub fn from_text(text: &str) -> Self {
        Self::from_text_observed(text).0
    }

    pub fn from_text_observed(text: &str) -> (Self, ParsedTheme) {
        let (mut theme, parsed) = Self::parse_tokens(text);
        if colours::entries(text)
            .iter()
            .any(|(key, _)| *key == "background")
        {
            theme.fit_gui_inks();
        }
        (theme, parsed)
    }

    pub(crate) fn parse_tokens(text: &str) -> (Self, ParsedTheme) {
        let values: Vec<_> = colours::entries(text)
            .into_iter()
            .filter_map(|(key, hex)| Some((key, u32::from_str_radix(&hex[1..], 16).ok()?)))
            .collect();
        let pick = |keys: &[&str], fallback| {
            keys.iter()
                .find_map(|key| values.iter().rev().find(|(name, _)| name == key))
                .map(|(_, value)| *value)
                .unwrap_or(fallback)
        };
        // Reuse ui/Theme.qml's canvas and src/tui/theme.rs's foreground fallbacks.
        let fallback_ink = 0xcacccc;
        let background = pick(&["background", "color0"], 0x101315);
        let foreground = pick(&["foreground", "color7"], fallback_ink);
        let accent = pick(
            &["accent", "blue", "color4", "foreground", "color7"],
            DEFAULT_ACCENT,
        );
        // ui/js/Palette.js:18 SURFACE_KEYS with ui/Theme.qml:46 fallbackColor.surface, the ground Theme.qml:330 lifts against.
        let surface = pick(&["dark_background", "background", "selection"], 0x181825);
        // src/theme/tokens.rs takes the last red or color1 line, else #a55555, as Commons.Color.urgent.
        let urgent = values
            .iter()
            .rfind(|(key, _)| *key == "red" || *key == "color1")
            .map_or(0xa55555, |(_, value)| *value);
        // ui/Theme.qml:342 lifts the accent to 3:1 on that surface for every theme, an empty file included.
        let raised = flea::ui_logic_rail_places::tagtheme::ensure_ratio(
            &format!("#{accent:06x}"),
            &format!("#{surface:06x}"),
            3.,
        );
        let frame = u32::from_str_radix(&raised[1..], 16).unwrap_or(accent);
        // The colour roles need no shell or font input, so an empty shell and the stock family resolve them.
        let resolved = flea::theme::Theme::resolve(text, "", "", None, "monospace");
        let marked = resolved.marked(color(gpui::rgb(accent).into()));
        let selection_overridden = values
            .iter()
            .any(|(key, _)| matches!(*key, "selection_background" | "selection_foreground"));
        let core = resolved.colors;
        let roles = Roles::from_core(&core);
        let hex = |value: u32| format!("#{value:06x}");
        let (ground, plane) = (hex(background), hex(surface));
        let named: Vec<(&str, String)> = values
            .iter()
            .map(|(name, value)| (*name, hex(*value)))
            .collect();
        let lifted = flea::ui_logic_doc_preview::code::inks(
            |key| {
                named
                    .iter()
                    .rev()
                    .find(|(name, _)| *name == key)
                    .map(|(_, value)| value.as_str())
            },
            &ground,
            &plane,
            &hex(foreground),
        );
        let ink = |text: &str| -> Hsla {
            u32::from_str_radix(text.trim_start_matches('#'), 16)
                .map_or(gpui::rgb(foreground).into(), |value| {
                    gpui::rgb(value).into()
                })
        };
        let metadata = Rgba::from(role(core.metadata));
        let muted = format!(
            "#{:02x}{:02x}{:02x}",
            (metadata.r * 255.).round() as u8,
            (metadata.g * 255.).round() as u8,
            (metadata.b * 255.).round() as u8
        );
        let gutter = ink(&flea::ui_logic_doc_preview::code::gutter_ink(
            &muted, &ground, &plane,
        ));
        let tags = tag_theme_filled(
            |key| {
                named
                    .iter()
                    .rev()
                    .find(|(name, _)| *name == key)
                    .map(|(_, hex)| hex.clone())
            },
            &ground,
            &plane,
        );
        let theme = Self {
            tag_listing_inks: tags.colors.map(|swatch| ink(&swatch)),
            glass: Default::default(),
            high_contrast: false,
            background: gpui::rgb(background).into(),
            foreground: gpui::rgb(foreground).into(),
            foreground_bright: role(core.foregroundBright),
            surface: gpui::rgb(surface).into(),
            accent: gpui::rgb(accent).into(),
            accent_frame: gpui::rgb(frame).into(),
            marked: role(marked.fill),
            marked_ink: marked.ink.map(role),
            selection_overridden,
            muted: roles.muted,
            metadata: roles.metadata,
            metadata_frame: roles.metadata_frame,
            muted_frame: roles.muted_frame,
            symlink: roles.symlink,
            executable: roles.executable,
            error: roles.error,
            error_on_surface: roles.error_on_surface,
            code_inks: [
                ink(&lifted[1]),
                ink(&lifted[2]),
                ink(&lifted[3]),
                ink(&lifted[4]),
                ink(&lifted[5]),
                ink(&lifted[6]),
            ],
            gutter,
            tag_menu_inks: tags.menu_colors.map(|swatch| ink(&swatch)),
            urgent: gpui::rgb(urgent).into(),
        };
        // ui/js/Palette.js:31-33 isPalette: any parsed colour makes the theme ready, ui/Theme.qml:357.
        let loaded = !values.is_empty();
        (theme, ParsedTheme(loaded))
    }

    /// Shell controls can repaint the marked plate, so resolve it again with both shell files.
    pub(crate) fn with_shell_marks(
        mut self,
        colors: &str,
        theme_shell: &str,
        user_shell: &str,
    ) -> Self {
        if theme_shell.is_empty() && user_shell.is_empty() {
            return self;
        }
        let core = flea::theme::Theme::resolve(colors, theme_shell, user_shell, None, "monospace");
        if core.shell_sets_selection() {
            let marked = core.marked(color(self.accent));
            self.marked = role(marked.fill);
            self.marked_ink = marked.ink.map(role);
            self.selection_overridden = true;
        }
        self
    }

    /// HIG list and rail-favorites draw the chrome strip on color-mix(in srgb, --surface 55%, --bg).
    pub fn chrome(&self) -> Hsla {
        let (s, b): (Rgba, Rgba) = (self.surface.into(), self.background.into());
        let mix = |s: f32, b: f32| s * 0.55 + b * 0.45;
        Rgba {
            r: mix(s.r, b.r),
            g: mix(s.g, b.g),
            b: mix(s.b, b.b),
            a: 1.,
        }
        .into()
    }

    pub fn roles(&self) -> Roles {
        Roles {
            muted: self.muted,
            muted_frame: self.muted_frame,
            metadata: self.metadata,
            metadata_frame: self.metadata_frame,
            symlink: self.symlink,
            executable: self.executable,
            error: self.error,
            error_on_surface: self.error_on_surface,
        }
    }
}

#[cfg(test)]
mod tests;
