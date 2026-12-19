use crate::palette::{color, role, Theme};
use flea::theme::{ensure_ratio, ratio, Color};
use gpui::Hsla;
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Colors {
    pub fg: Hsla,
    pub bright: Hsla,
    pub accent: Hsla,
    pub focus: Hsla,
    pub on_accent: Hsla,
    pub quiet: Hsla,
    pub rail_quiet: Hsla,
    pub off: Hsla,
    pub off_thumb: Hsla,
    pub urgent: Hsla,
    pub on_urgent: Hsla,
    pub urgent_label: Hsla,
    pub field: Hsla,
    pub well: Hsla,
    pub pill: Hsla,
    pub pill_ink: Hsla,
    pub idle: Hsla,
}

thread_local! {
    static LAST: Cell<Option<(Theme, Hsla, Hsla, Colors)>> = const { Cell::new(None) };
}

pub(crate) const ROW_FOCUS: f32 = 0.08;
pub(crate) const ROW_HOVER: f32 = 0.04;
pub(crate) const CURSOR: f32 = 0.18;
pub(crate) const MARK: f32 = 0.16;

impl Colors {
    pub fn for_theme(theme: Theme, background: Hsla, foreground: Hsla) -> Self {
        if let Some((held, bg, fg, colors)) = LAST.get()
            && (held, bg, fg) == (theme, background, foreground)
        {
            return colors;
        }
        let colors = Self::resolve(theme, background, foreground);
        LAST.set(Some((theme, background, foreground, colors)));
        colors
    }

    fn resolve(theme: Theme, background: Hsla, foreground: Hsla) -> Self {
        let opaque = |ink| color(ink).alpha(1.).quantized();
        let bg = opaque(background);
        let surface = if background == theme.background {
            opaque(theme.surface)
        } else {
            bg
        };
        let fg = opaque(foreground);
        let accent = opaque(theme.accent);
        let light = fg.luminance() < surface.luminance();
        let extreme = if light { Color::BLACK } else { Color::WHITE };
        let bright = if foreground == theme.foreground {
            opaque(theme.foreground_bright)
        } else {
            fg.mix(extreme, 0.7).quantized()
        };
        let wash = |ground: Color, ink, alpha| ground.mix(ink, alpha).quantized();
        let quiet = wash(wash(bg, fg, 0.08), accent, 0.35);
        let row = wash(surface, fg, 0.08);
        let rail_quiet = wash(row, accent, 0.35);
        let adjacent = [
            bg,
            surface,
            row,
            wash(bg, fg, 0.18),
            wash(surface, fg, 0.18),
            wash(bg, accent, 0.16),
            wash(surface, accent, 0.16),
            wash(surface, accent, 0.20),
        ];
        let on = |fill| {
            if ratio(fill, bg) >= 4.5 {
                bg
            } else {
                contrasting(fill)
            }
        };
        let focus = [bright, extreme]
            .into_iter()
            .flat_map(|target| {
                (0..=20).map(move |step| wash(accent, target, f64::from(step) / 20.))
            })
            .find(|&ink| {
                ratio(ink, quiet).min(ratio(ink, rail_quiet)) >= 3.15
                    && adjacent.iter().all(|&ground| ratio(ink, ground) >= 3.)
                    && ratio(ink, on(ink)) >= 4.5
            })
            .unwrap_or_else(|| contrasting(quiet));
        let off = (0..=20)
            .map(|step| wash(row, fg, f64::from(step) / 20.))
            .find(|&ink| ratio(ink, row).min(ratio(ink, surface)) >= 3.2)
            .unwrap_or_else(|| contrasting(row));
        let (well, pill) = steps(bg, surface, row, fg);
        let muted = opaque(theme.muted);
        let idle = (0..=20)
            .map(|step| wash(muted, fg, f64::from(step) / 20.))
            .find(|&ink| ratio(ink, well) >= 4.82)
            .unwrap_or_else(|| ensure_ratio(fg, well, 4.82));
        let urgent = opaque(theme.urgent);
        let urgent_tint = wash(surface, urgent, 0.20);
        Self {
            fg: role(fg),
            bright: role(bright),
            accent: role(accent),
            focus: role(focus),
            on_accent: role(on(focus)),
            quiet: role(quiet),
            rail_quiet: role(rail_quiet),
            off: role(off),
            off_thumb: role(contrasting(off)),
            urgent: role(urgent),
            on_urgent: role(contrasting(urgent)),
            urgent_label: role(ensure_ratio(urgent, urgent_tint, 4.5)),
            field: role(field(bg, surface, fg, extreme)),
            well: role(well),
            pill: role(pill),
            pill_ink: role(ensure_ratio(bright, pill, 5.2)),
            idle: role(idle),
        }
    }
}

fn contrasting(fill: Color) -> Color {
    if ratio(fill, Color::BLACK) >= ratio(fill, Color::WHITE) {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

fn field(bg: Color, surface: Color, fg: Color, text_extreme: Color) -> Color {
    let ground_extreme = contrasting(text_extreme);
    let mut candidates = [ground_extreme, fg, text_extreme]
        .into_iter()
        .flat_map(|ink| {
            (1..=100).map(move |step| surface.mix(ink, f64::from(step) / 100.).quantized())
        })
        .filter(|&fill| ratio(fill, bg).min(ratio(fill, surface)) >= 1.15);
    candidates
        .clone()
        .find(|&fill| ratio(fill, fg) >= 4.5)
        .or_else(|| candidates.next())
        .unwrap_or(ground_extreme)
}

fn steps(bg: Color, surface: Color, row: Color, fg: Color) -> (Color, Color) {
    const SEPARATION: f64 = 3.15;
    let distinct = |well| {
        [bg, surface, row]
            .into_iter()
            .all(|ground| ratio(well, ground) >= 1.1)
            && ratio(well, Color::WHITE) >= SEPARATION
    };
    let well = [Color::BLACK, fg, Color::WHITE]
        .into_iter()
        .flat_map(|ink| {
            (1..=100).map(move |step| surface.mix(ink, f64::from(step) / 100.).quantized())
        })
        .find(|&well| distinct(well))
        .unwrap_or(Color::BLACK);
    let pill = (0..=100)
        .map(|step| well.mix(Color::WHITE, f64::from(step) / 100.).quantized())
        .find(|&pill| {
            // Leave contrast for the thinnest segmented glyph after rasterization.
            let glyph = pill.mix(contrasting(pill), 0.56).quantized();
            ratio(pill, well) >= SEPARATION && ratio(pill, glyph) >= 4.85
        })
        .unwrap_or(Color::WHITE);
    (well, pill)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_palettes_keep_the_edge_and_control_contrast() {
        for (bg, surface, fg, accent) in [
            ("000000", "000000", "d0d0d4", "e68e0d"),
            ("121212", "171717", "bebebe", "e68e0d"),
            ("121826", "182234", "d6dde8", "7aa2f7"),
            ("1f1f28", "22222c", "dcd7ba", "dcd7ba"),
            ("101315", "15191c", "cacccc", "798186"),
            ("eff1f5", "eff1f5", "4c4f69", "1e66f5"),
        ] {
            let theme = Theme::from_text(&format!(
                "background='#{bg}'\ndark_background='#{surface}'\nforeground='#{fg}'\naccent='#{accent}'"
            ));
            let colors = Colors::for_theme(theme, theme.background, theme.foreground);
            let ground = color(theme.surface).quantized();
            let wash = ground.mix(color(theme.foreground), 0.08).quantized();
            assert_eq!(colors.focus.a, 1.);
            assert!(
                ratio(color(colors.focus), color(colors.quiet)) >= 3.15,
                "{bg}"
            );
            assert!(ratio(color(colors.focus), wash) >= 3., "{bg}");
            assert!(
                ratio(color(colors.focus), color(colors.on_accent)) >= 4.5,
                "{bg}"
            );
            assert!(
                ratio(color(colors.off), wash).min(ratio(color(colors.off), ground)) >= 3.2,
                "{bg}"
            );
            assert!(
                ratio(color(colors.pill), color(colors.well)) >= 3.15,
                "{bg}"
            );
            assert!(ratio(color(colors.idle), color(colors.well)) >= 4.8, "{bg}");
            assert!(
                ratio(color(colors.pill_ink), color(colors.pill)) >= 4.5,
                "{bg}"
            );
        }
    }
    #[test]
    fn custom_surfaces_drive_well_and_pill_even_with_a_reference_background() {
        let steps_on = |surface| {
            let theme = Theme::from_text(&format!(
                "background='#000000'\ndark_background='#{surface}'\nforeground='#e6d6c2'\naccent='#b7abdc'"
            ));
            let colors = Colors::for_theme(theme, theme.background, theme.foreground);
            assert!(ratio(color(colors.well), color(theme.surface)) >= 1.1);
            assert!(ratio(color(colors.well), color(colors.pill)) >= 3.15);
            (colors.well, colors.pill)
        };
        let (first_well, first_pill) = steps_on("244559");
        let (other_well, other_pill) = steps_on("47364c");
        assert_ne!(first_well, other_well);
        assert_ne!(first_pill, other_pill);
    }

    #[test]
    fn resting_text_wells_separate_from_change_icon_and_dialog_surfaces() {
        use crate::{g2::file_ops::palette::CardPalette, list::Palette};

        for spec in [
            "background='#000000'\nforeground='#d0d0d4'",
            "background='#eff1f5'\nforeground='#4c4f69'",
            "background='#121826'\ndark_background='#182234'\nforeground='#d6dde8'",
        ] {
            let style = gpui::TextStyle::default();
            let theme = Theme::from_text(spec);
            let list = Palette::inherited(&style, theme);
            let icon_card = CardPalette::from_list(&list, 0.);
            let dialog = CardPalette::from_theme(&style, theme, 8.);
            for card in [icon_card, dialog] {
                assert_eq!(card.controls.field.a, 1.);
                assert!(
                    ratio(color(card.controls.field), color(card.surface)) >= 1.15,
                    "{spec}"
                );
            }
        }
    }
}
