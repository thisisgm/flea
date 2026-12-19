use crate::palette::{color, role, Theme};
use flea::theme::{ensure_ratio, ratio, Color};
use gpui::Hsla;
use std::cell::RefCell;

mod tokens;
pub(crate) use tokens::{Colors, CURSOR, MARK, ROW_FOCUS, ROW_HOVER};

type Key = (Theme, Hsla, Hsla);
type Cache = [Option<(Key, Colors)>; 4];

thread_local! {
    static CACHE: RefCell<Cache> = const { RefCell::new([None; 4]) };
    #[cfg(test)]
    static RESOLVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const TEXT_RATIO: f64 = 4.55;

impl Colors {
    pub fn for_theme(theme: Theme, background: Hsla, foreground: Hsla) -> Self {
        let key = (theme, background, foreground);
        CACHE.with_borrow_mut(|cache| {
            if let Some((index, colors)) = cache.iter().enumerate().find_map(|(index, entry)| {
                let (held, colors) = entry.as_ref()?;
                (*held == key).then_some((index, *colors))
            }) {
                cache[..=index].rotate_right(1);
                return colors;
            }
            let colors = Self::resolve(theme, background, foreground);
            cache.rotate_right(1);
            cache[0] = Some((key, colors));
            colors
        })
    }

    fn resolve(theme: Theme, background: Hsla, foreground: Hsla) -> Self {
        #[cfg(test)]
        RESOLVES.set(RESOLVES.get() + 1);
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
        let quiet_row = wash(bg, fg, f64::from(ROW_FOCUS));
        let quiet = wash(quiet_row, accent, 0.35);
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
        let grounds = [surface, bg];
        let row_grounds = [surface, bg, row, quiet_row];
        let separates = |fill| contrast_on(fill, &grounds);
        let plate_ground = if (bg.luminance() > surface.luminance()) == !light {
            bg
        } else {
            surface
        };
        let (well, pill) = steps(surface, &row_grounds, fg, light);
        let secondary = [1.17, 1.26, 1.35, 1.44].map(|floor| {
            steps_toward(plate_ground, extreme)
                .find(|&fill| separates(fill) >= floor)
                .unwrap_or(extreme)
        });
        let pill_weight = ratio(pill, well)
            .max(ratio(pill, surface))
            .max(ratio(pill, bg));
        let primary = [0.18, 0.38, 0.58].map(|margin| {
            steps_toward(plate_ground, focus)
                .chain(steps_toward(focus, extreme))
                .find(|&fill| separates(fill) >= pill_weight + margin)
                .unwrap_or(extreme)
        });
        let [rest, hover, press] = primary.map(|fill| ratio(fill, surface));
        let primary = if hover > rest + 0.04 && press > hover + 0.04 {
            primary
        } else {
            // A strong pill can exhaust the contrast range. Space the fills back from the extreme.
            let limit = contrasting(surface);
            [0.18, 0.09, 0.].map(|amount| wash(limit, surface, amount))
        };
        let hover_fill = wash(well, fg, f64::from(ROW_HOVER));
        let field = field(bg, surface, fg, extreme);
        let focus_field = |fill| {
            ratio(fill, fg) >= TEXT_RATIO
                && grounds
                    .iter()
                    .all(|&ground| ratio(fill, ground) >= ratio(field, ground).max(1.15))
        };
        let field_focus = [wash(field, fg, f64::from(ROW_FOCUS)), contrasting(extreme)]
            .into_iter()
            .find(|&fill| focus_field(fill))
            .unwrap_or(field);
        let muted = opaque(theme.muted);
        let idle_floor = if light { 5.1 } else { 4.82 };
        let idle = (0..=20)
            .map(|step| wash(muted, fg, f64::from(step) / 20.))
            .find(|&ink| ratio(ink, well) >= idle_floor)
            .unwrap_or_else(|| ensure_ratio(fg, well, idle_floor));
        let error = if (background, foreground) == (theme.background, theme.foreground) {
            color(theme.error)
        } else {
            color(super::Roles::for_inherited(background, foreground, theme.urgent).error)
        };
        let field_error = error_fill(field, error, fg);
        let field_error_focus = error_fill(field_focus, error, fg);
        let (urgent, urgent_label) = urgent_colors(surface, opaque(theme.urgent));
        Self {
            fg: role(fg),
            bright: role(bright),
            accent: role(accent),
            focus: role(focus),
            on_accent: role(on(focus)),
            quiet: role(quiet),
            quiet_row: role(quiet_row),
            quiet_cursor: role(wash(bg, fg, f64::from(ROW_HOVER))),
            rail_quiet: role(rail_quiet),
            off: role(off),
            muted: role(ink_on(muted, extreme, &row_grounds, 5.2)),
            control_ink: role(ink_on(
                idle,
                extreme,
                &[field, field_focus, field_error, field_error_focus],
                TEXT_RATIO,
            )),
            secondary: secondary.map(role),
            primary: primary.map(role),
            off_thumb: role(contrasting(off)),
            urgent: role(urgent),
            on_urgent: role(contrasting(urgent)),
            urgent_label: role(urgent_label),
            field: role(field),
            field_focus: role(field_focus),
            field_error: role(field_error),
            field_error_focus: role(field_error_focus),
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
    let field = field.quantized();
    let fill = field.mix(error, 0.12).quantized();
    if fill != field && ratio(fg, fill) >= TEXT_RATIO {
        return fill;
    }
    // Repair contrast at full tint strength, then strengthen the tint if the repair muted it.
    let repair = |fill| ensure_ratio(fill, fg, TEXT_RATIO).quantized();
    let repaired = repair(fill);
    let red = repaired.r - field.r;
    let green = repaired.g - field.g;
    let blue = repaired.b - field.b;
    let distance_squared = red * red + green * green + blue * blue;
    if distance_squared >= (6. / 255_f64).powi(2) && ratio(fg, repaired) >= TEXT_RATIO {
        return repaired;
    }
    let stronger = repair(field.mix(error, 0.24).quantized());
    for candidate in [stronger, repaired] {
        if candidate != field && ratio(fg, candidate) >= TEXT_RATIO {
            return candidate;
        }
    }

    // An extreme ground can quantize both repairs back to the normal field.
    let extreme = contrasting(fg);
    let tint = if extreme == Color::BLACK {
        Color::rgb(4. / 255., 0., 0.)
    } else {
        Color::rgb(1., 254. / 255., 254. / 255.)
    };
    if tint == field {
        return extreme;
    }
    tint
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

fn ink_on(seed: Color, extreme: Color, grounds: &[Color], floor: f64) -> Color {
    std::iter::once(seed)
        .chain(steps_toward(seed, extreme))
        .find(|&ink| grounds.iter().all(|&ground| ratio(ink, ground) >= floor))
        .unwrap_or(extreme)
}

fn contrast_on(ink: Color, grounds: &[Color]) -> f64 {
    grounds
        .iter()
        .map(|&ground| ratio(ink, ground))
        .fold(f64::INFINITY, f64::min)
}

fn steps(surface: Color, row_grounds: &[Color], fg: Color, light: bool) -> (Color, Color) {
    let separates = |well| contrast_on(well, row_grounds) >= 1.15;
    if light {
        let pill = Color::WHITE;
        let well = steps_toward(surface, fg)
            .find(|&well| ratio(well, pill) >= 1.47 && separates(well))
            .unwrap_or(Color::BLACK);
        return (well, pill);
    }

    // Near black there is no room to recess the well, so give it a shallow raised step.
    let well = steps_toward(surface, Color::BLACK)
        .chain(steps_toward(surface, fg))
        .chain(steps_toward(surface, Color::WHITE))
        .find(|&well| separates(well))
        .unwrap_or(surface);
    // Stop at the first visible lift and leave headroom for light ink.
    let mut pill = surface;
    for step in steps_toward(surface, fg) {
        if ratio(step, Color::WHITE) < 5.2 {
            break;
        }
        pill = step;
        if pill.luminance() > well.luminance()
            && ratio(pill, well) >= 1.35
            && ratio(pill, surface) >= 1.20
        {
            break;
        }
    }
    (well, pill)
}

#[cfg(test)]
#[path = "controls_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "field_focus_tests.rs"]
mod field_focus_tests;
