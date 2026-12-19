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
    pub field_focus: Hsla,
    pub field_error: Hsla,
    pub field_error_focus: Hsla,
    pub well: Hsla,
    pub pill: Hsla,
    pub pill_ink: Hsla,
    pub idle: Hsla,
    pub hover_fill: Hsla,
    pub hover_ink: Hsla,
}

thread_local! {
    static LAST: Cell<Option<(Theme, Hsla, Hsla, Colors)>> = const { Cell::new(None) };
}

pub(crate) const ROW_FOCUS: f32 = 0.08;
pub(crate) const ROW_HOVER: f32 = 0.04;
pub(crate) const CURSOR: f32 = 0.18;
pub(crate) const MARK: f32 = 0.16;
const TEXT_RATIO: f64 = 4.55;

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
        let (well, pill) = steps(surface, fg, light);
        let hover_fill = wash(well, fg, f64::from(ROW_HOVER));
        let field = field(bg, surface, fg, extreme);
        let field_wash = wash(field, fg, f64::from(ROW_FOCUS));
        let toward_text = (field_wash.luminance() - field.luminance())
            * (extreme.luminance() - field.luminance());
        let field_focus = if toward_text >= 0. && ratio(field_wash, fg) >= 4.5 {
            field_wash
        } else {
            field
        };
        let muted = opaque(theme.muted);
        let idle = (0..=20)
            .map(|step| wash(muted, fg, f64::from(step) / 20.))
            .find(|&ink| ratio(ink, well) >= 4.82)
            .unwrap_or_else(|| ensure_ratio(fg, well, 4.82));
        let error = if (background, foreground) == (theme.background, theme.foreground) {
            color(theme.error)
        } else {
            color(super::Roles::for_inherited(background, foreground, theme.urgent).error)
        };
        let (urgent, urgent_label) = urgent_colors(surface, opaque(theme.urgent));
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
            urgent_label: role(urgent_label),
            field: role(field),
            field_focus: role(field_focus),
            field_error: role(error_fill(field, error, fg)),
            field_error_focus: role(error_fill(field_focus, error, fg)),
            well: role(well),
            pill: role(pill),
            pill_ink: role(ensure_ratio(bright, pill, 5.2)),
            idle: role(idle),
            hover_fill: role(hover_fill),
            hover_ink: role(ensure_ratio(fg, hover_fill, 4.5)),
        }
    }
}

fn error_fill(field: Color, error: Color, fg: Color) -> Color {
    (0..=12)
        .rev()
        .map(|step| field.mix(error, f64::from(step) / 100.).quantized())
        .find(|&fill| ratio(fg, fill) >= TEXT_RATIO)
        .unwrap_or_else(|| ensure_ratio(field, fg, TEXT_RATIO))
}

fn urgent_colors(surface: Color, urgent: Color) -> (Color, Color) {
    let clears = |ink, tint| {
        [0.20, 0.24, 0.28].into_iter().all(|alpha| {
            let wash = surface.mix(tint, alpha);
            ratio(ink, wash).min(ratio(ink, wash.quantized())) >= TEXT_RATIO
        })
    };
    let (tint, target) = std::iter::once(urgent)
        .chain(steps_toward(urgent, surface))
        .find_map(|tint| {
            [Color::BLACK, Color::WHITE]
                .into_iter()
                .find(|&ink| clears(ink, tint))
                .map(|ink| (tint, ink))
        })
        .unwrap_or_else(|| (surface, contrasting(surface)));
    let ink = std::iter::once(urgent)
        .chain(steps_toward(urgent, target))
        .find(|&ink| clears(ink, tint))
        .unwrap_or(target);
    (tint, ink)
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

fn steps_toward(from: Color, to: Color) -> impl Iterator<Item = Color> {
    (1..=100).map(move |step| from.mix(to, f64::from(step) / 100.).quantized())
}

fn steps(surface: Color, fg: Color, light: bool) -> (Color, Color) {
    if light {
        let pill = Color::WHITE;
        let well = steps_toward(surface, fg)
            .find(|&well| ratio(well, pill) >= 1.47 && ratio(well, surface) >= 1.15)
            .unwrap_or_else(|| surface.mix(Color::BLACK, 0.16).quantized());
        return (well, pill);
    }

    // Near black there is no room to recess the well, so give it a shallow raised step.
    let recessed = surface.mix(Color::BLACK, 0.5).quantized();
    let well = if ratio(recessed, surface) >= 1.09 {
        recessed
    } else {
        steps_toward(surface, fg)
            .find(|&well| ratio(well, surface) >= 1.25)
            .unwrap_or(surface)
    };
    // Stop at the first visible lift and leave headroom for light ink.
    let mut pill = surface;
    for step in steps_toward(surface, fg) {
        if ratio(step, Color::WHITE) < 5.2 {
            break;
        }
        pill = step;
        if ratio(pill, well) >= 1.35 && ratio(pill, surface) >= 1.20 {
            break;
        }
    }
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
            assert_control_steps(theme, colors);
        }
    }
    #[test]
    fn custom_surfaces_drive_well_and_pill_even_with_a_reference_background() {
        let steps_on = |surface| {
            let theme = Theme::from_text(&format!(
                "background='#000000'\ndark_background='#{surface}'\nforeground='#e6d6c2'\naccent='#b7abdc'"
            ));
            let colors = Colors::for_theme(theme, theme.background, theme.foreground);
            assert_control_steps(theme, colors);
            (colors.well, colors.pill)
        };
        let (first_well, first_pill) = steps_on("244559");
        let (other_well, other_pill) = steps_on("47364c");
        assert_ne!(first_well, other_well);
        assert_ne!(first_pill, other_pill);
    }

    fn assert_control_steps(theme: Theme, colors: Colors) {
        let well = color(colors.well);
        let pill = color(colors.pill);
        let pill_ink = color(colors.pill_ink);
        let surface = color(theme.surface);
        let fg = color(colors.fg);
        let lift = ratio(pill, well);
        assert!(
            (1.25..=2.).contains(&lift),
            "well {well:?}, pill {pill:?}, lift {lift}"
        );
        assert!(ratio(well, surface) >= 1.08);
        if fg.luminance() < surface.luminance() {
            assert!(well.luminance() >= 0.58, "{well:?}");
            assert!(pill.luminance() >= 0.9 && pill_ink.luminance() < well.luminance());
        } else {
            assert!(pill.luminance() <= 0.12, "{pill:?}");
            assert!(pill_ink.luminance() > pill.luminance());
            assert!(color(colors.field_focus).luminance() >= color(colors.field).luminance());
        }
        assert_error_contrast(theme, colors);
        assert!(ratio(color(colors.idle), well) >= 4.5);
        assert!(ratio(pill_ink, pill) >= 4.5);
        assert!(ratio(color(colors.hover_ink), color(colors.hover_fill)) >= 4.5);
        assert_eq!(colors.hover_fill.a, 1.);
        assert_eq!(
            color(colors.hover_fill).argb(),
            well.mix(fg, f64::from(ROW_HOVER)).quantized().argb()
        );
        assert!(ratio(fg, color(colors.field_focus)) >= 4.5);
    }

    fn assert_error_contrast(theme: Theme, colors: Colors) {
        let surface = color(theme.surface).quantized();
        let fg = color(theme.foreground).quantized();
        for fill in [colors.field_error, colors.field_error_focus] {
            assert!(ratio(fg, color(fill).quantized()) >= 4.5, "{theme:?}");
        }
        for alpha in [0.20, 0.24, 0.28] {
            let fill = surface.mix(color(colors.urgent).quantized(), alpha);
            let contrast = ratio(color(colors.urgent_label).quantized(), fill.quantized());
            assert!(contrast >= 4.5, "{alpha}: {contrast}, {theme:?}");
        }
    }

    #[test]
    fn error_contrast_clears_stock_and_mid_grey_palettes() {
        let fixture = include_str!("../../../../tests/fixtures/theme-palettes.json");
        let stock = flea::jsondoc::parse(fixture).unwrap();
        let palettes = stock.get("palettes").unwrap().as_object().unwrap();
        let specs = palettes.iter().map(|(_, text)| text.as_str().unwrap());
        for spec in specs.chain([
            "background='#606060'\nforeground='#f0f0f0'\nred='#800000'",
            "background='#8c8c8c'\nforeground='#000000'\nred='#800000'",
        ]) {
            let theme = Theme::from_text(spec);
            let colors = Colors::for_theme(theme, theme.background, theme.foreground);
            assert_error_contrast(theme, colors);
        }
    }

    #[test]
    fn theme_steps_follow_light_and_tinted_surfaces() {
        for spec in [
            "background='#ffffff'\ndark_background='#f9f5ed'\nforeground='#69656d'",
            "background='#1a1b26'\ndark_background='#1f2335'\nforeground='#c0caf5'",
            "background='#191724'\ndark_background='#1f1d2e'\nforeground='#e0def4'",
            "background='#161218'\ndark_background='#211825'\nforeground='#eac9b8'",
        ] {
            let theme = Theme::from_text(spec);
            assert_control_steps(
                theme,
                Colors::for_theme(theme, theme.background, theme.foreground),
            );
        }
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
