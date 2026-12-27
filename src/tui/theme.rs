use flea::colours;
use std::collections::HashMap;
#[path = "theme_depth.rs"]
mod depth;
#[path = "theme_source.rs"]
mod source;
use depth::color;
#[cfg(test)]
pub(super) use depth::no_color;
pub use depth::Depth;
pub(super) use source::PaletteSource;
pub use source::Watch;
#[cfg(test)]
use source::{read, read_at, settled, settled_at, DesktopPaths, THEME_BYTES};

// The one background fallback, and ui/Theme.qml carries the same literal for the same reason.
const BACKGROUND_FALLBACK: &str = "#101315";
// The ground is the terminal's own default background, so its padding and the strip past the last whole cell match the cells.
const GROUND: &str = "\x1b[49m";
// ui/Theme.qml's textContrast, frameContrast and hueFloor, and the Qt.darker step its metadata ink takes.
const TEXT_CONTRAST: f64 = 4.5;
// Still 4.5:1 once each channel is rounded.
const CURSOR_CONTRAST: f64 = 4.6;
const FRAME_CONTRAST: f64 = 3.0;
const HUE_FLOOR: f64 = 0.2;
const DARKER_STEP: f64 = 1.4;
// Row washes over the ground, with contrast limits for marked and focused rows.
const MARK_ALPHA_MAX: f64 = 0.35;
const MARK_ALPHA_MIN: f64 = 0.12;
const MARK_ALPHA_STEP: f64 = 0.01;
const SELECTED_ALPHA: f64 = 0.18;
const CURSOR_ALPHA_PERCENT: u32 = 18;
const TAB_ALPHA: f64 = 0.08;
const MATCH_ALPHA: f64 = 0.14;
const BORDER_ALPHA: f64 = 0.12;
// Overlay inks: the rule is the muted frame at 40%, a default button's wash the raw accent at 14%, an unavailable row the window's 55%, and the card scrim mixes everything halfway to the ground.
const RULE_ALPHA: f64 = 0.40;
const WASH_ALPHA: f64 = 0.14;
const UNAVAILABLE_ALPHA: f64 = 0.55;
const SCRIM_ALPHA: f64 = 0.5;
// The prompt field's 7% fill, and its selection's accent wash eased down from 24% only as far as foreground text needs.
const FIELD_ALPHA: f64 = 0.07;
const STEM_ALPHA_MAX: f64 = 0.24;
const STEM_ALPHA_MIN: f64 = 0.06;

#[derive(Clone, PartialEq, Eq)]
pub struct Theme {
    pub foreground: String,
    pub muted: String,
    pub meta: String,
    pub accent: String,
    pub error: String,
    pub background: String,
    pub symlink: String,
    pub executable: String,
    pub selected: String,
    pub cursor: String,
    // The focused row's text, lifted off its own fill where the plain inks fall short of 4.5:1 there.
    pub cursor_ink: String,
    pub cursor_muted: String,
    pub marked: String,
    pub tab: String,
    pub match_fill: String,
    pub border: String,
    // The window's control frame (a media track) and the card frame eased to 3:1 under the menu wash.
    pub track: String,
    pub frame: String,
    pub rule: String,
    pub wash: String,
    pub unavailable: String,
    pub unavailable_word: String,
    pub field: String,
    pub stem: String,
    pub ext: String,
    // Syntax inks in bat's ANSI order: red, green, yellow, blue, magenta, cyan.
    pub syntax: [String; super::syntax::SYNTAX_INKS],
    // The ground as #rrggbb, for a decoder that veils a page with it.
    pub ground: String,
    pub depth: Depth,
    // The same palette behind a card's scrim; None on the scrim itself.
    pub dim: Option<Box<Theme>>,
}
impl Theme {
    pub fn path() -> std::path::PathBuf {
        source::path()
    }
    #[cfg(test)]
    pub fn load() -> Self { Self::from_text(&read(&Self::path()).unwrap_or_default()) }
    // The ink that marks matched letters: a fill on a plain row, bold where the row already has one.
    pub fn match_ink(&self, lifted: bool) -> &str {
        if lifted { "\x1b[1m" } else if self.depth.reverses() { "\x1b[1;4m" } else { &self.match_fill }
    }
    pub fn base(&self) -> String { format!("\x1b[0m{}{}", self.background, self.foreground) }
    #[cfg(test)]
    pub(super) fn from_text(text: &str) -> Self { Self::with_depth(text, Depth::Truecolor) }
    pub fn with_depth(text: &str, depth: Depth) -> Self {
        Self::with_ground(text, depth, false)
    }
    pub(super) fn from_source(source: &PaletteSource, depth: Depth) -> Self {
        Self::with_ground(&source.text, depth, source.explicit_ground)
    }
    pub(super) fn with_ground(text: &str, depth: Depth, explicit_ground: bool) -> Self {
        Self {
            dim: Some(Box::new(Self::build(text, depth, true, explicit_ground))),
            ..Self::build(text, depth, false, explicit_ground)
        }
    }
    fn build(text: &str, depth: Depth, scrim: bool, explicit_ground: bool) -> Self {
        let values = parse(text);
        let pick = |keys: &[&str], fallback: &str| {
            keys.iter().find_map(|key| values.get(*key)).map(String::as_str).unwrap_or(fallback).to_owned()
        };
        let foreground = pick(&["foreground", "color7"], "#cacccc");
        let background = pick(&["background", "color0"], BACKGROUND_FALLBACK);
        let accent = pick(&["accent", "color4", "blue"], "#cacccc");
        let surface = pick(&["dark_background", "background", "selection", "color0"], BACKGROUND_FALLBACK);
        let darker = rgb(&foreground).map(|v| (v * 255.0 / DARKER_STEP).round() as u8);
        let darker = format!("#{:02x}{:02x}{:02x}", darker[0], darker[1], darker[2]);
        let muted = contrast(&contrast(&pick(&["muted"], &darker), &background), &surface);
        let muted_frame = ensure(&pick(&["muted"], &darker), &background, FRAME_CONTRAST);
        let meta = contrast(&contrast(&darker, &background), &surface);
        let mut mark_alpha = MARK_ALPHA_MAX;
        while mark_alpha > MARK_ALPHA_MIN && ratio(rgb(&foreground), rgb(&blend(&foreground, &background, mark_alpha))) < TEXT_CONTRAST { mark_alpha -= MARK_ALPHA_STEP; }
        let (cursor, cursor_ink) = cursor_colors(&foreground, &background, &accent);
        let field = blend(&foreground, &background, FIELD_ALPHA);
        let mut stem_alpha = STEM_ALPHA_MAX;
        while stem_alpha > STEM_ALPHA_MIN && ratio(rgb(&foreground), rgb(&blend(&accent, &field, stem_alpha))) < TEXT_CONTRAST { stem_alpha = ((stem_alpha - MARK_ALPHA_STEP) * 100.0).round() / 100.0; }
        let error = pick(&["urgent"], "#a55555");
        let channels = rgb(&error);
        let high = channels.into_iter().fold(0.0_f64, f64::max);
        let low = channels.into_iter().fold(1.0_f64, f64::min);
        let error = if high == 0.0 || (high - low) / high <= HUE_FLOOR { foreground.clone() } else { contrast(&error, &background) };
        let encode = |hex: &str, bg| {
            let hex = if scrim { blend(hex, &background, SCRIM_ALPHA) } else { hex.to_owned() };
            if bg { color(&hex, true, depth) } else { depth::ink(&hex, &background, depth) }
        };
        let syntax = [["red", "color1"], ["green", "color2"], ["yellow", "color3"], ["blue", "color4"], ["magenta", "color5"], ["cyan", "color6"]]
            .map(|keys| encode(&contrast(&pick(&keys, &foreground), &background), false));
        Self {
            foreground: encode(&foreground, false), muted: encode(&muted, false), meta: encode(&meta, false),
            accent: encode(&ensure(&accent, &surface, FRAME_CONTRAST), false), error: encode(&error, false),
            background: if explicit_ground {
                encode(&background, true)
            } else {
                GROUND.into()
            },
            symlink: encode(&contrast(&pick(&["cyan", "color6"], "#94e2d5"), &background), false),
            executable: encode(&contrast(&pick(&["green", "color2"], "#a6e3a1"), &background), false),
            selected: encode(&blend(&foreground, &background, SELECTED_ALPHA), true),
            cursor_ink: encode(&cursor_ink, false),
            cursor_muted: encode(&ensure(&muted, &cursor, CURSOR_CONTRAST), false),
            cursor: encode(&cursor, true),
            marked: encode(&blend(&foreground, &background, mark_alpha), true),
            tab: encode(&blend(&foreground, &background, TAB_ALPHA), true),
            match_fill: encode(&blend(&foreground, &background, MATCH_ALPHA), true),
            border: encode(&blend(&foreground, &background, BORDER_ALPHA), false),
            track: encode(&muted_frame, false),
            frame: encode(&ensure(&ensure(&muted_frame, &background, FRAME_CONTRAST), &blend(&foreground, &background, TAB_ALPHA), FRAME_CONTRAST), false),
            rule: encode(&blend(&muted_frame, &background, RULE_ALPHA), false),
            wash: encode(&blend(&accent, &background, WASH_ALPHA), true),
            unavailable: encode(&blend(&error, &background, UNAVAILABLE_ALPHA), false),
            unavailable_word: encode(&blend(&muted, &background, UNAVAILABLE_ALPHA), false),
            stem: encode(&blend(&accent, &field, stem_alpha), true), ext: encode(&ensure(&muted, &field, TEXT_CONTRAST), false),
            field: encode(&field, true), syntax, ground: background.clone(), depth, dim: None,
        }
    }
}
// Keep readable filename ink, or lift it for a palette that starts below the contrast floor.
fn cursor_colors(ink: &str, ground: &str, accent: &str) -> (String, String) {
    let fill = |percent| blend(accent, ground, f64::from(percent) / 100.0);
    let cursor = fill(CURSOR_ALPHA_PERCENT);
    let rgb_ink = rgb(ink);
    if ratio(rgb_ink, rgb(&cursor)) >= TEXT_CONTRAST {
        return (cursor, ink.into());
    }
    if ratio(rgb_ink, rgb(ground)) < TEXT_CONTRAST {
        let lifted = ensure(ink, &cursor, CURSOR_CONTRAST);
        return (cursor, lifted);
    }
    let cursor = (0..CURSOR_ALPHA_PERCENT).rev().map(fill)
        .find(|fill| ratio(rgb_ink, rgb(fill)) >= TEXT_CONTRAST)
        .unwrap_or_else(|| ground.into());
    (cursor, ink.into())
}
fn blend(foreground: &str, background: &str, opacity: f64) -> String {
    let channel = |i| {
        let fg = u8::from_str_radix(&foreground[i..i + 2], 16).unwrap_or(0) as f64;
        let bg = u8::from_str_radix(&background[i..i + 2], 16).unwrap_or(0) as f64;
        (fg * opacity + bg * (1.0 - opacity)).round() as u8
    };
    format!("#{:02x}{:02x}{:02x}", channel(1), channel(3), channel(5))
}
// Sample input: accent = "#a9b665"; values outside six-digit RGB are ignored.
fn parse(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for (key, value) in colours::entries(text) {
        out.insert(key.into(), value.into());
        if matches!(key, "red" | "color1") { out.insert("urgent".into(), value.into()); }
    }
    out
}
fn rgb(hex: &str) -> [f64; 3] {
    [1, 3, 5].map(|start| u8::from_str_radix(&hex[start..start + 2], 16).unwrap_or(0) as f64 / 255.0)
}
fn luminance(rgb: [f64; 3]) -> f64 {
    let linear = rgb.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
    linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722
}
fn ratio(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
fn contrast(foreground: &str, background: &str) -> String { ensure(foreground, background, TEXT_CONTRAST) }
fn ensure(foreground: &str, background: &str, minimum: f64) -> String {
    // Keep this calculation aligned with ui/js/Contrast.js, including its rounded RGB result.
    const SEARCH_STEPS: usize = 18;
    let (fg, bg) = (rgb(foreground), rgb(background));
    if ratio(fg, bg) >= minimum { return foreground.into(); }
    let toward = if luminance(bg) > 0.179 { 0.0 } else { 1.0 };
    let (mut low, mut high) = (0.0, 1.0);
    let mut best = [toward; 3];
    for _ in 0..SEARCH_STEPS {
        let mid = (low + high) / 2.0;
        let candidate = fg.map(|c| c + (toward - c) * mid);
        if ratio(candidate, bg) >= minimum { best = candidate; high = mid; }
        else { low = mid; }
    }
    let [red, green, blue] = best.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{red:02x}{green:02x}{blue:02x}")
}

fn ansi(hex: &str, bg: bool) -> String {
    let channel = |start| u8::from_str_radix(&hex[start..start + 2], 16).unwrap_or(0);
    format!(
        "\x1b[{};2;{};{};{}m",
        if bg { 48 } else { 38 },
        channel(1),
        channel(3),
        channel(5)
    )
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "ground_tests.rs"]
mod ground_tests;
#[cfg(test)]
#[path = "mono_tests.rs"]
mod mono_tests;
