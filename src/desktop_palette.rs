//! GTK colour definitions converted to Flea palette text for sessions without Omarchy.

use crate::desktop_theme::{ACCENT_RATIO, TEXT_RATIO};
use crate::theme::{ensure_ratio, parse_colors, ratio, Color};
use std::collections::HashMap;

// `@a` naming `@b` naming `@a` must end, and real themes chain two or three names at most.
const MAX_HOPS: usize = 8;

// Move GTK foreground one third toward its background to soften secondary ink on light and dark palettes.
const MUTED_BLEND_TOWARD_BACKGROUND: f64 = 1.0 / 3.0;

// Sample input: "a /* b */ c" gives "a   c"; an unclosed comment runs to the end, as in CSS.
fn uncommented(sheet: &str) -> String {
    let mut out = String::with_capacity(sheet.len());
    let mut rest = sheet;
    while let Some(open) = rest.find("/*") {
        out.push_str(&rest[..open]);
        out.push(' ');
        match rest[open + 2..].find("*/") {
            Some(close) => rest = &rest[open + 2 + close + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

// Sample input: "@define-color accent_color #c4c0ff;" or "@define-color x @accent_bg_color;".
fn defines(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.split(';').filter_map(|chunk| {
        let (_, rest) = chunk.rsplit_once("@define-color")?;
        let (name, value) = rest.trim().split_once(char::is_whitespace)?;
        Some((name, value.trim_start()))
    })
}

// "#abc", "#aabbcc" and "#aabbccdd" give "#aabbcc"; anything else gives None.
fn hex(value: &str) -> Option<String> {
    let digits = value.strip_prefix('#')?;
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        3 => Some(digits.chars().flat_map(|c| [c, c]).collect()),
        6 | 8 => Some(digits[..6].to_owned()),
        _ => None,
    }
    .map(|six| format!("#{}", six.to_ascii_lowercase()))
}

/// Palette lines for supported colours, with each later definition replacing its earlier namesake.
pub fn colours_text(sheets: &[&str]) -> String {
    let sheets: Vec<String> = sheets.iter().map(|sheet| uncommented(sheet)).collect();
    let mut named: HashMap<&str, &str> = HashMap::new();
    for sheet in &sheets {
        named.extend(defines(sheet));
    }
    // A name as written, or KDE's Breeze export of it; the two stay apart so one can name the other.
    let lookup = |name: &str| {
        named
            .get(name)
            .or_else(|| named.get(format!("{name}_breeze").as_str()))
            .copied()
    };
    let resolve = |name: &str| {
        let mut value = lookup(name)?;
        for _ in 0..MAX_HOPS {
            match value.strip_prefix('@') {
                Some(next) => value = lookup(next)?,
                None => return hex(value),
            }
        }
        None
    };
    let preferred = |names: &[&str]| names.iter().find_map(|name| resolve(name));
    let background = preferred(&["window_bg_color", "theme_bg_color"]);
    let foreground = preferred(&["window_fg_color", "theme_fg_color"]);
    let muted = foreground
        .as_deref()
        .and_then(Color::parse)
        .zip(background.as_deref().and_then(Color::parse))
        .map(|(ink, ground)| ink.mix(ground, MUTED_BLEND_TOWARD_BACKGROUND).hex());
    [
        ("background", background),
        ("foreground", foreground),
        (
            "accent",
            preferred(&["accent_bg_color", "accent_color", "theme_selected_bg_color"]),
        ),
        (
            "dark_background",
            preferred(&["sidebar_bg_color", "view_bg_color", "theme_base_color"]),
        ),
        (
            "red",
            preferred(&["error_color", "destructive_bg_color", "error_bg_color"]),
        ),
        ("muted", muted),
    ]
    .into_iter()
    .filter_map(|(key, colour)| Some(format!("{key} = '{}'\n", colour?)))
    .collect()
}

pub(crate) fn complete(mut text: String) -> Option<String> {
    let colors = parse_colors(&text);
    let background = *colors.get("background")?;
    let foreground = *colors.get("foreground")?;
    if ratio(foreground, background) < TEXT_RATIO {
        return None;
    }
    if !colors.contains_key("dark_background") {
        push_color(&mut text, "dark_background", background);
    }
    if let Some(&accent) = colors.get("accent") {
        let lifted = ensure_ratio(accent, background, ACCENT_RATIO);
        if lifted != accent {
            push_color(&mut text, "accent", lifted);
        }
    }
    Some(text)
}

pub(crate) fn extract_accent(text: &str) -> Option<Color> {
    parse_colors(text).remove("accent")
}

pub(crate) fn push_color(text: &mut String, key: &str, color: Color) {
    use std::fmt::Write;
    writeln!(text, "{key} = '{}'", color.hex()).expect("writing to String");
}

#[cfg(test)]
mod tests {
    use super::colours_text;
    use crate::theme::{ratio, Theme};

    fn assert_muted_ink(background: &str, foreground: &str, surface: &str) {
        let sheet = format!(
            "@define-color window_bg_color {background};\n\
             @define-color window_fg_color {foreground};\n\
             @define-color sidebar_bg_color {surface};"
        );
        let text = colours_text(&[&sheet]);
        let colors = Theme::resolve(&text, "", "", None, "monospace").colors;
        let primary = ratio(colors.foreground, colors.background);
        for ink in [colors.muted, colors.mutedFrame] {
            let contrast = ratio(ink, colors.background);
            assert!(
                contrast < primary,
                "{} on {background} is {contrast:.2}:1, foreground {foreground} is {primary:.2}:1",
                ink.hex()
            );
        }
        for ground in [colors.background, colors.surface] {
            assert!(ratio(colors.muted, ground) >= 4.5);
        }
    }

    #[test]
    fn gtk_light_muted_ink_recedes_from_foreground() {
        assert_muted_ink("#fafafa", "#1e1e1e", "#ebebeb");
    }

    #[test]
    fn gtk_dark_muted_ink_recedes_from_foreground() {
        assert_muted_ink("#242424", "#ffffff", "#303030");
    }

    #[test]
    fn libadwaita_names_fill_every_key_and_a_reference_resolves() {
        let sheet = "/* Generated with Matugen */\n\
            @define-color accent_color #c4c0ff;\n\
            @define-color accent_bg_color #C4C0FF;\n\
            @define-color window_bg_color #201f25;\n\
            @define-color window_fg_color #e5e1e9;\n\
            @define-color view_bg_color #1c1b21;\n\
            @define-color sidebar_bg_color @view_bg_color;\n\
            @define-color error_bg_color #f2b8b5;";
        assert_eq!(
            colours_text(&[sheet]),
            "background = '#201f25'\nforeground = '#e5e1e9'\naccent = '#c4c0ff'\n\
             dark_background = '#1c1b21'\nred = '#f2b8b5'\nmuted = '#a3a0a8'\n"
        );
    }

    #[test]
    fn breeze_export_is_read_and_a_later_sheet_wins() {
        let breeze = "@define-color theme_bg_color_breeze #202326;\n\
            @define-color theme_fg_color_breeze #fcfcfc;\n\
            @define-color theme_selected_bg_color_breeze #3daee9;\n\
            @define-color error_color_breeze #da4453;";
        let dms = "@define-color accent_bg_color #c4c0ff;";
        let text = colours_text(&[breeze, dms]);
        assert!(text.contains("background = '#202326'"));
        assert!(text.contains("foreground = '#fcfcfc'"));
        assert!(text.contains("accent = '#c4c0ff'"));
        assert!(text.contains("red = '#da4453'"));
    }

    #[test]
    fn a_plain_name_that_points_at_its_breeze_export_keeps_the_colour() {
        let sheet = "@define-color theme_bg_color_breeze #202326;\n\
            @define-color theme_bg_color @theme_bg_color_breeze;\n\
            @define-color theme_fg_color_breeze #fcfcfc;\n\
            @define-color theme_fg_color #eeeeee;\n\
            @define-color theme_selected_bg_color @theme_hover_color;\n\
            @define-color theme_hover_color_breeze #3daee9;";
        assert_eq!(
            colours_text(&[sheet]),
            "background = '#202326'\nforeground = '#eeeeee'\naccent = '#3daee9'\nmuted = '#a9aaab'\n"
        );
    }

    #[test]
    fn a_commented_out_define_never_paints() {
        let sheet =
            "@define-color window_bg_color #ffffff; /* @define-color window_bg_color #000000; */\n\
            /* @define-color accent_bg_color #ff0000; */ @define-color window_fg_color #101010;\n\
            /* unclosed @define-color view_bg_color #00ff00;";
        assert_eq!(
            colours_text(&[sheet]),
            "background = '#ffffff'\nforeground = '#101010'\nmuted = '#606060'\n"
        );
    }

    #[test]
    fn a_later_function_hides_an_earlier_plain_colour_with_the_same_name() {
        let earlier = "@define-color window_bg_color #000000;";
        let later = "@define-color window_bg_color rgba(0, 0, 0, 0.5);";
        assert_eq!(colours_text(&[earlier, later]), "");
    }

    #[test]
    fn functions_loops_and_short_values_are_skipped() {
        let sheet = "@define-color window_bg_color rgba(0, 0, 0, 0.5);\n\
            @define-color a @b;\n@define-color b @a;\n@define-color accent_bg_color @a;\n\
            @define-color window_fg_color #fff;\n@define-color view_bg_color #12345;";
        assert_eq!(colours_text(&[sheet]), "foreground = '#ffffff'\n");
        assert_eq!(colours_text(&[]), "");
    }
}

#[cfg(test)]
#[path = "desktop_palette_proptest.rs"]
mod proptests;
