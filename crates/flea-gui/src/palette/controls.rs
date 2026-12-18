use crate::palette::{color, role, Theme};
use flea::theme::{ensure_ratio, ratio, Color};
use gpui::{rgb, Hsla};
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
        let (well, pill) = steps(bg, surface, row, light);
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
            well: role(well),
            pill: role(pill),
            pill_ink: role(ensure_ratio(bright, pill, 4.55)),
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

fn steps(bg: Color, surface: Color, row: Color, light: bool) -> (Color, Color) {
    // Reference steps match the audited palette grounds, including Glass's opaque local well.
    let sample = |value| color(rgb(value).into()).quantized();
    let reference = [
        (0x000000, 0x1e1e22, 0x383840),
        (0x121212, 0x0a0a0a, 0x262626),
        (0x121826, 0x060a12, 0x344156),
        (0x1f1f28, 0x15151c, 0x343446),
        (0x101315, 0x080a0b, 0x252c31),
        (0xeff1f5, 0xd0d5df, 0xffffff),
    ];
    if let Some((_, well, pill)) = reference
        .into_iter()
        .find(|&(base, _, _)| sample(base) == bg)
    {
        return (sample(well), sample(pill));
    }
    let low = surface
        .mix(Color::BLACK, if light { 0.14 } else { 0.5 })
        .quantized();
    let well = if ratio(low, surface) >= 1.09 || light {
        low
    } else {
        ensure_ratio(surface, row, 1.14).quantized()
    };
    let pill = (0..=20)
        .map(|step| well.mix(Color::WHITE, f64::from(step) / 20.).quantized())
        .find(|&ink| ratio(ink, well) >= 1.31)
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
                ratio(color(colors.pill), color(colors.well)) >= 1.30,
                "{bg}"
            );
            assert!(ratio(color(colors.idle), color(colors.well)) >= 4.8, "{bg}");
            assert!(
                ratio(color(colors.pill_ink), color(colors.pill)) >= 4.5,
                "{bg}"
            );
        }
    }
}
