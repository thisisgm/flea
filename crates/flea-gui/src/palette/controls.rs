use crate::palette::{color, role, Theme};
use flea::theme::{ensure_ratio, ratio, Color};
use gpui::Hsla;
use std::cell::RefCell;

mod tokens;
pub(crate) use tokens::{Colors, CURSOR, MARK, ROW_FOCUS, ROW_HOVER};

type Key = (Theme, Hsla, Hsla, bool);
type Cache = [Option<(Key, Colors)>; 4];

thread_local! {
    static CACHE: RefCell<Cache> = const { RefCell::new([None; 4]) };
    #[cfg(test)]
    static RESOLVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const TEXT_RATIO: f64 = 4.55;

pub(crate) fn track(ground: Hsla, accent: Hsla) -> (Hsla, Hsla) {
    type Track = ((Hsla, Hsla), (Hsla, Hsla));
    thread_local! { static LAST: std::cell::Cell<Option<Track>> = const { std::cell::Cell::new(None) }; }
    let key = (ground, accent);
    if let Some((_, pair)) = LAST.get().filter(|(cached, _)| *cached == key) {
        return pair;
    }
    let base = color(ground).alpha(1.).quantized();
    let extreme = contrasting(base);
    let rest = ink_on(base, extreme, &[base], 3.02);
    let played = ink_on(color(accent).quantized(), extreme, &[base, rest], 3.02);
    let pair = (role(rest), role(played));
    LAST.set(Some((key, pair)));
    pair
}

impl Colors {
    pub fn field_border(&self, active: bool) -> Hsla {
        if active {
            self.focus
        } else {
            self.bezel
        }
    }

    pub fn for_theme(theme: Theme, background: Hsla, foreground: Hsla) -> Self {
        Self::cached((theme, background, foreground, false))
    }

    pub fn for_picker_search(theme: Theme, background: Hsla, foreground: Hsla) -> Self {
        Self::cached((theme, background, foreground, true))
    }

    fn cached(key: Key) -> Self {
        CACHE.with_borrow_mut(|cache| {
            if let Some((index, colors)) = cache.iter().enumerate().find_map(|(index, entry)| {
                let (held, colors) = entry.as_ref()?;
                (*held == key).then_some((index, *colors))
            }) {
                cache[..=index].rotate_right(1);
                return colors;
            }
            let colors = Self::resolve(key);
            cache.rotate_right(1);
            cache[0] = Some((key, colors));
            colors
        })
    }

    fn resolve((theme, background, foreground, picker_search): Key) -> Self {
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
        let light = contrasting(surface) == Color::BLACK;
        let extreme = if light { Color::BLACK } else { Color::WHITE };
        let bright = if foreground == theme.foreground {
            opaque(theme.foreground_bright)
        } else {
            fg.mix(extreme, 0.7).quantized()
        };
        let wash = |ground: Color, ink, alpha| ground.mix(ink, alpha).quantized();
        let quiet_row = wash(bg, fg, f64::from(ROW_FOCUS));
        let row = wash(surface, fg, 0.08);
        let grounds = [surface, bg];
        let rows = [surface, bg, row, quiet_row];
        let adjacent = [
            bg,
            surface,
            row,
            quiet_row,
            wash(bg, fg, 0.18),
            wash(surface, fg, 0.18),
            wash(bg, accent, 0.18),
            wash(surface, accent, 0.20),
        ];
        let off = ink_on(row, extreme, &adjacent, 3.55);
        let quiet = ink_on(quiet_row, extreme, &rows, 3.05);
        let rail_wash = ink_on(surface, fg, &[surface], 1.18);
        let rail_quiet = ink_on(quiet, extreme, &[rail_wash], 3.05);
        let plate_ground = if (bg.luminance() > surface.luminance()) != light {
            bg
        } else {
            surface
        };
        let plate = |floor| {
            steps_toward(plate_ground, extreme)
                .find(|&fill| contrast_on(fill, &grounds) >= floor)
                .unwrap_or(extreme)
        };
        let fits_text = |fill: Color, floor: f64| {
            contrast_on(fill, &grounds) >= floor && ratio(fg, fill) >= TEXT_RATIO
        };
        let field_plate = |floor| {
            steps_toward(plate_ground, extreme)
                .find(|&fill| fits_text(fill, floor))
                .or_else(|| {
                    steps_toward(plate_ground, contrasting(extreme))
                        .find(|&fill| fits_text(fill, floor))
                })
                .unwrap_or_else(|| {
                    steps_toward(plate_ground, extreme)
                        .find(|&fill| contrast_on(fill, &grounds) >= floor)
                        .unwrap_or(extreme)
                })
        };
        let secondary = [1.41, 1.51, 1.61, 1.72].map(plate);
        let (field, field_focus) = if light {
            (wash(surface, Color::WHITE, 0.72), Color::WHITE)
        } else {
            (field_plate(1.15), field_plate(1.20))
        };
        let bezel = plate(3.08);
        let bezel = if picker_search {
            ink_on(bezel, extreme, &[bg, field], 3.10)
        } else {
            bezel
        };
        let (well, pill) = steps(surface, &rows, fg, light);
        let hover_fill = wash(well, fg, f64::from(ROW_HOVER));
        let muted = opaque(theme.muted);
        let idle = ink_on(muted, extreme, &[well, hover_fill], 5.55);
        let error = if (background, foreground) == (theme.background, theme.foreground) {
            color(theme.error)
        } else {
            color(super::Roles::for_inherited(background, foreground, theme.urgent).error)
        };
        let field_error = error_fill(field, error, fg);
        let field_error_focus = error_fill(field_focus, error, fg);
        let red = opaque(theme.urgent);
        let red = if red.r > red.g && red.r > red.b && red.saturation() > 0.2 {
            red
        } else {
            red.mix(Color::rgb(0.92, 0.16, 0.22), 0.65).quantized()
        };
        let (urgent, urgent_label) = urgent_colors(grounds, red);
        let focus = ink_on(accent, extreme, &adjacent, 3.55);
        let focus = ink_on(
            focus,
            extreme,
            &[field, field_focus, field_error, field_error_focus],
            3.55,
        );
        // Preserve the theme hue while separating pane edges and the solid checkbox tick.
        let focus = ink_on(focus, extreme, &[quiet, rail_quiet], 2.04);
        let focus = ink_on(focus, extreme, &[contrasting(extreme)], 7.1);
        let primary = [0., 0.15, 0.30].map(|amount| wash(focus, extreme, amount));
        let primary = if primary[0] == primary[1] || primary[1] == primary[2] {
            [0., 0.06, 0.12].map(|amount| wash(focus, surface, amount))
        } else {
            primary
        };
        let on_accent = contrasting(focus);
        let text = ink_on(fg, extreme, &[field, field_focus], 7.);

        Self {
            fg: role(text),
            bright: role(bright),
            accent: role(accent),
            focus: role(focus),
            on_accent: role(on_accent),
            bezel: role(bezel),
            quiet: role(quiet),
            quiet_row: role(quiet_row),
            quiet_cursor: role(wash(bg, fg, f64::from(ROW_HOVER))),
            rail_wash: role(rail_wash),
            rail_quiet: role(rail_quiet),
            off: role(off),
            muted: role(ink_on(muted, extreme, &rows, 5.55)),
            control_ink: role(ink_on(
                idle,
                extreme,
                &[field, field_focus, field_error, field_error_focus],
                5.55,
            )),
            secondary: secondary.map(role),
            primary: primary.map(role),
            off_thumb: role(contrasting(off)),
            urgent: role(urgent),

            urgent_label: role(urgent_label),
            field: role(field),
            field_focus: role(field_focus),
            field_error: role(field_error),
            field_error_focus: role(field_error_focus),
            well: role(well),
            pill: role(pill),
            pill_ink: role(ensure_ratio(bright, pill, 7.05)),
            idle: role(idle),
            hover_fill: role(hover_fill),
            hover_ink: role(ensure_ratio(fg, hover_fill, 5.55)),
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

fn urgent_colors([surface, bg]: [Color; 2], urgent: Color) -> (Color, Color) {
    let clears = |ink, tint| {
        [0.20, 0.24, 0.28].into_iter().all(|alpha| {
            [surface, bg].into_iter().all(|base| {
                let wash = base.mix(tint, alpha);
                ratio(ink, wash).min(ratio(ink, wash.quantized())) >= 5.58
            })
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

impl Theme {
    // Keep the shared theme parser faithful to its source. Fit the GUI roles after parsing.
    pub(super) fn fit_gui_inks(&mut self) {
        let bg = color(self.background).quantized();
        let surface = color(self.surface).quantized();
        // Split-mode custom themes need separate card and listing inks.
        if contrasting(bg) != contrasting(surface) {
            return;
        }
        let fit = |ink: Hsla, grounds: &[Color], floor| {
            let seed = color(ink).quantized();
            if contrast_on(seed, grounds) >= floor {
                return ink;
            }
            role(ink_on(seed, contrasting(bg), grounds, floor))
        };
        self.foreground = fit(self.foreground, &[bg, surface], 8.65);
        let row = |base: Color| base.mix(color(self.foreground), 0.08).quantized();
        let grounds = [bg, surface, row(bg), row(surface)];
        self.foreground_bright = fit(self.foreground_bright, &grounds, 7.05);
        self.muted = fit(self.muted, &grounds, 5.55);
        self.metadata = fit(self.metadata, &grounds, 5.55);
        self.metadata_frame = fit(self.metadata_frame, &grounds, 5.55);
        self.muted_frame = fit(self.muted_frame, &grounds, 3.55);
        self.accent_frame = fit(self.accent_frame, &grounds, 3.55);
    }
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
    let extreme = if light { Color::BLACK } else { Color::WHITE };
    let well = steps_toward(surface, fg)
        .chain(steps_toward(surface, extreme))
        .find(|&well| {
            contrast_on(well, row_grounds) >= 1.26 && (!light || ratio(well, Color::WHITE) >= 3.05)
        })
        .unwrap_or(surface);
    // A raised plate needs dark lettering even when the rest of the sheet uses light ink.
    let pill = if light {
        Color::WHITE
    } else {
        ink_on(
            ink_on(well, Color::WHITE, &[well], 3.05),
            Color::WHITE,
            &[Color::BLACK],
            7.1,
        )
    };
    (well, pill)
}

#[cfg(test)]
#[path = "controls_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "field_focus_tests.rs"]
mod field_focus_tests;
