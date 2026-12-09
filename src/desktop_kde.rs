//! KDE color schemes use INI groups and decimal RGB or hex values.

use crate::{desktop_ini::entries, theme::Color};
use std::collections::HashMap;

// Sample input: 239,240,241 or #232629.
fn color(value: &str) -> Option<Color> {
    if value.starts_with('#') && value.len() == 7 {
        return Color::parse(value);
    }
    let mut fields = value.split(',');
    let mut channel = || fields.next()?.trim().parse::<u8>().ok();
    let [red, green, blue] = [channel()?, channel()?, channel()?];
    if let Some(alpha) = fields.next() {
        alpha.trim().parse::<u8>().ok()?;
    }
    if fields.next().is_some() {
        return None;
    }
    Some(Color::rgb(
        f64::from(red) / 255.0,
        f64::from(green) / 255.0,
        f64::from(blue) / 255.0,
    ))
}

pub(crate) fn colours_text(ini: &str) -> String {
    let values: HashMap<_, _> = entries(ini)
        .filter_map(|(section, key, value)| Some(((section, key), color(value)?)))
        .collect();
    let get = |section, key| values.get(&(section, key)).copied();
    let view = |key| get("Colors:View", key).or_else(|| get("Colors:Window", key));
    let background = view("BackgroundNormal");
    let surface = get("Colors:Window", "BackgroundNormal")
        .or_else(|| get("Colors:View", "BackgroundAlternate"))
        .or(background);
    let accent = get("General", "AccentColor")
        .or_else(|| get("Colors:Selection", "BackgroundNormal"))
        .or_else(|| get("Colors:View", "DecorationFocus"));
    [
        ("background", background),
        ("dark_background", surface),
        ("foreground", view("ForegroundNormal")),
        ("accent", accent),
        ("red", view("ForegroundNegative")),
        ("muted", view("ForegroundInactive")),
        ("green", view("ForegroundPositive")),
        ("cyan", view("ForegroundLink")),
        ("yellow", view("ForegroundNeutral")),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some(format!("{key} = '{}'\n", value?.hex())))
    .collect()
}
