//! Shared desktop theme selection. GUI reads the live portal and TUI reads its cache.

use crate::{
    desktop_ini::entries,
    desktop_palette::{colours_text, complete, extract_accent, push_color},
    theme::{ensure_ratio, Color},
};

pub const TEXT_RATIO: f64 = 4.5;
pub const ACCENT_RATIO: f64 = 3.0;
pub const HIGH_CONTRAST_ACCENT_RATIO: f64 = TEXT_RATIO;
const SCHEME_DEFAULT: u32 = 0;
pub const SCHEME_DARK: u32 = 1;
pub const SCHEME_LIGHT: u32 = 2;
pub const CONTRAST_HIGH: u32 = 1;
pub const CHANNEL_MAX: f64 = u8::MAX as f64;

pub const PORTAL_CACHE: &str = "flea/portal-appearance";
const CACHE_HEADER: &str = "flea-portal-appearance 1";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortalAppearance {
    pub scheme: u32,
    pub accent: Option<[u8; 3]>,
    pub contrast: u32,
}

impl PortalAppearance {
    pub fn cache_text(self) -> String {
        let mut text = format!(
            "{CACHE_HEADER}\nscheme={}\ncontrast={}\n",
            self.scheme, self.contrast
        );
        if let Some(accent) = self.accent {
            push_color(&mut text, "accent", rgb8(accent));
        }
        text
    }

    // Sample input: flea-portal-appearance 1\nscheme=2\ncontrast=0\naccent = '#3584e4'
    pub fn from_cache(text: &str) -> Option<Self> {
        let (header, body) = text.split_once('\n')?;
        if header != CACHE_HEADER {
            return None;
        }
        let mut entries = entries(body);
        let (_, "scheme", scheme) = entries.next()? else {
            return None;
        };
        let (_, "contrast", contrast) = entries.next()? else {
            return None;
        };
        let scheme = scheme.parse().ok()?;
        let contrast = contrast.parse().ok()?;
        if scheme > SCHEME_LIGHT || contrast > CONTRAST_HIGH {
            return None;
        }
        let accent = match entries.next() {
            Some((_, "accent", value)) => {
                let value = value.strip_prefix('\'')?.strip_suffix('\'')?;
                if value.len() != 7 {
                    return None;
                }
                let c = Color::parse(value)?;
                Some([c.r, c.g, c.b].map(|v| (v * CHANNEL_MAX).round() as u8))
            }
            None => None,
            _ => return None,
        };
        entries.next().is_none().then_some(Self {
            scheme,
            accent,
            contrast,
        })
    }
}

fn rgb8([r, g, b]: [u8; 3]) -> Color {
    Color::rgb(
        f64::from(r) / CHANNEL_MAX,
        f64::from(g) / CHANNEL_MAX,
        f64::from(b) / CHANNEL_MAX,
    )
}

pub fn is_kde(desktop: &str) -> bool {
    desktop
        .split(':')
        .any(|part| part.eq_ignore_ascii_case("KDE"))
}

#[derive(Default)]
pub struct Desktop<'a> {
    pub user: &'a str,
    pub kde: &'a str,
    pub gtk4: [&'a str; 3],
    pub gtk3: [&'a str; 2],
    pub settings: [&'a str; 2],
    pub kde_first: bool,
}

#[derive(Default)]
pub struct Palette {
    pub text: String,
    pub gtk: bool,
    pub high_contrast: bool,
}

impl Desktop<'_> {
    fn native(&self, mut visit: impl FnMut(String, bool) -> bool) {
        let kde = || crate::desktop_kde::colours_text(self.kde);
        if self.kde_first && visit(kde(), false) {
            return;
        }
        if visit(colours_text(&self.gtk4), true) || visit(colours_text(&self.gtk3), true) {
            return;
        }
        if !self.kde_first {
            visit(kde(), false);
        }
    }

    // Keep the first partial accent for a lower tier while looking for a complete native palette.
    fn disk(&self) -> (Option<Palette>, Option<Color>) {
        if !crate::theme::parse_colors(self.user).is_empty() {
            return (
                Some(Palette {
                    text: self.user.into(),
                    ..Palette::default()
                }),
                None,
            );
        }
        let mut palette = None;
        let mut accent = None;
        self.native(|text, gtk| {
            accent = accent.or_else(|| extract_accent(&text));
            palette = complete(text).map(|text| Palette {
                text,
                gtk,
                ..Palette::default()
            });
            palette.is_some()
        });
        (palette, accent)
    }

    pub fn has_disk_palette(&self) -> bool {
        self.disk().0.is_some()
    }
}

/// Omarchy is gated by its state directory, even while a theme swap leaves the file absent.
pub fn resolve(
    omarchy: Option<&str>,
    omarchy_dir: bool,
    desktop: &Desktop<'_>,
    portal: Option<PortalAppearance>,
) -> Palette {
    if omarchy_dir || omarchy.is_some() {
        return Palette {
            text: omarchy.unwrap_or_default().into(),
            ..Palette::default()
        };
    }
    let (disk, partial_accent) = desktop.disk();
    if let Some(palette) = disk {
        return palette;
    }
    let hint = desktop.settings.into_iter().find_map(prefer_dark);
    let Some(appearance) = portal else {
        return hint.map_or_else(Palette::default, |dark| stock(!dark, false, None));
    };
    let light = match appearance.scheme {
        SCHEME_DARK => false,
        SCHEME_LIGHT => true,
        _ => hint == Some(false),
    };
    let high_contrast = appearance.contrast == CONTRAST_HIGH;
    let accent = appearance.accent.map(rgb8).or(partial_accent);
    if appearance.scheme == SCHEME_DEFAULT && !high_contrast && accent.is_none() && hint.is_none() {
        return Palette::default();
    }
    stock(light, high_contrast, accent)
}

// Sample input: [Settings]\ngtk-application-prefer-dark-theme=1
fn prefer_dark(ini: &str) -> Option<bool> {
    entries(ini)
        .filter(|&(group, key, _)| {
            group == "Settings" && key == "gtk-application-prefer-dark-theme"
        })
        .filter_map(|(_, _, value)| match value.to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        })
        .last()
}

fn stock(light: bool, high_contrast: bool, tint: Option<Color>) -> Palette {
    let colors = match (light, high_contrast) {
        (false, false) => [
            "#101315", "#181b1f", "#d4d7da", "#8b949e", "#7aa2f7", "#e06c75",
        ],
        (true, false) => [
            "#f6f7f9", "#eaedf1", "#1e2229", "#57606a", "#1e66f5", "#c73545",
        ],
        (false, true) => [
            "#080a0c", "#121519", "#f4f6f8", "#b8bec4", "#8ec0ff", "#ff7b89",
        ],
        (true, true) => [
            "#ffffff", "#eef0f4", "#0e1116", "#3a3f47", "#0b4fd6", "#a81326",
        ],
    };
    let [background, surface, foreground, muted, accent, red] =
        colors.map(|hex| Color::parse(hex).expect("stock color"));
    // The surface is closer to mid-gray than the canvas in each stock palette.
    let accent = ensure_ratio(
        tint.unwrap_or(accent),
        surface,
        if high_contrast {
            HIGH_CONTRAST_ACCENT_RATIO
        } else {
            ACCENT_RATIO
        },
    );
    let mut text = String::new();
    for (key, color) in [
        ("background", background),
        ("dark_background", surface),
        ("foreground", foreground),
        ("muted", muted),
        ("accent", accent),
        ("red", red),
    ] {
        push_color(&mut text, key, color);
    }
    Palette {
        text,
        high_contrast,
        ..Palette::default()
    }
}

/// The header button order a GTK settings.ini names. Sample input: "[Settings]\ngtk-decoration-layout=close:\n" gives "close:".
pub fn decoration_layout(settings_ini: &str) -> Option<&str> {
    // GTK keeps the last value of a repeated key.
    entries(settings_ini)
        .filter(|(section, key, _)| *section == "Settings" && *key == "gtk-decoration-layout")
        .last()
        .map(|(_, _, value)| value.trim_matches('"'))
}

#[cfg(test)]
#[path = "desktop_theme_tests.rs"]
mod tests;
