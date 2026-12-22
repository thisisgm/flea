use crate::palette::{color, role, Theme};
use flea::theme::{ensure_ratio, ratio, Color};
use gpui::Hsla;
use std::cell::RefCell;

mod segments;
mod tokens;
mod tracks;
pub(crate) use tokens::{Colors, Segments, CURSOR, MARK, ROW_FOCUS, ROW_HOVER};
pub(crate) use tracks::{track, volume_track};

type Key = (Theme, Hsla, Hsla, bool);
type Cache = [Option<(Key, Colors)>; 4];

thread_local! {
    static CACHE: RefCell<Cache> = const { RefCell::new([None; 4]) };
    #[cfg(test)]
    static RESOLVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const TEXT_RATIO: f64 = 4.55;

impl Colors {
    pub fn field_border(&self, _active: bool) -> Hsla {
        self.bezel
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
        let secondary_plate = |floor: f64| {
            steps_toward(plate_ground, fg)
                .chain(steps_toward(plate_ground, extreme))
                .find(|&fill| contrast_on(fill, &grounds) >= floor)
                .unwrap_or(extreme)
        };
        let secondary = [1.12, 1.24, 1.38, 1.24].map(secondary_plate);
        let secondary_focus = [1.50, 1.64, 1.78].map(|floor| {
            let candidates = || {
                steps_toward(secondary[0], extreme).take_while(|&fill| ratio(fill, extreme) >= 7.10)
            };
            candidates()
                .find(|&fill| ratio(fill, secondary[0]) >= floor)
                .or_else(|| candidates().last())
                .unwrap_or(secondary[0])
        });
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
        let well = steps(surface, &rows, fg, light);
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
        let primary_tint = [0.22, 0.30, 0.38].map(|amount| wash(surface, focus, amount));
        let primary_label = ink_on(focus, extreme, &primary_tint, 4.65);
        let (urgent, urgent_label) = urgent_colors(grounds, red);
        let urgent_tint = [0.20, 0.26, 0.32].map(|amount| wash(surface, urgent, amount));
        let urgent_solid = [0., 0.12, 0.24].map(|amount| wash(urgent, extreme, amount));
        let on_accent = contrasting(focus);
        let pill = focus;
        let pill_ink = on_accent;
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
            disabled_ink: role(ink_on(
                surface.mix(fg, 0.52).quantized(),
                extreme,
                &adjacent,
                3.55,
            )),
            muted: role(ink_on(muted, extreme, &rows, 5.55)),
            control_ink: role(ink_on(
                idle,
                extreme,
                &[field, field_focus, field_error, field_error_focus],
                5.55,
            )),
            secondary: secondary.map(role),
            secondary_focus: secondary_focus.map(role),
            primary: primary.map(role),
            primary_tint: primary_tint.map(role),
            primary_label: role(primary_label),
            off_thumb: role(contrasting(off)),
            urgent: role(urgent),
            urgent_solid: urgent_solid.map(role),
            urgent_tint: urgent_tint.map(role),

            urgent_label: role(urgent_label),
            field: role(field),
            field_focus: role(field_focus),
            field_error: role(field_error),
            field_error_focus: role(field_error_focus),
            well: role(well),
            pill: role(pill),
            pill_ink: role(pill_ink),
            idle: role(idle),
            hover_fill: role(hover_fill),
            hover_ink: role(ensure_ratio(fg, hover_fill, 5.55)),
            segments: Segments::resolve(
                surface,
                if theme.high_contrast { fg } else { text },
                bright,
                light,
                theme.high_contrast,
            ),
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
        [0.16, 0.20, 0.26, 0.32].into_iter().all(|alpha| {
            [surface, bg].into_iter().all(|base| {
                let wash = base.mix(tint, alpha);
                ratio(ink, wash).min(ratio(ink, wash.quantized())) >= 5.58
            })
        })
    };
    let extreme = contrasting(surface);
    let candidates = || {
        std::iter::once(urgent)
            .chain(steps_toward(urgent, extreme))
            .chain(steps_toward(urgent, surface))
            .filter(|&fill| ratio(contrasting(fill), fill) >= 4.65 && clears(extreme, fill))
    };
    let tint = candidates()
        .find(|&fill| {
            [surface, bg]
                .into_iter()
                .all(|base| ratio(fill, base.mix(fill, 0.20).quantized()) >= 3.12)
        })
        .or_else(|| candidates().next())
        .unwrap_or(urgent);
    let target = extreme;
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
        // Fitting captions can raise the contrast floor for semantic error ink.
        let muted = color(self.muted).quantized();
        self.error = fit(self.error, &[bg], 4.5_f64.max(ratio(muted, bg)));
        self.error_on_surface = fit(
            self.error_on_surface,
            &[surface],
            4.5_f64.max(ratio(muted, surface)),
        );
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

fn steps(surface: Color, row_grounds: &[Color], fg: Color, light: bool) -> Color {
    let extreme = if light { Color::BLACK } else { Color::WHITE };
    steps_toward(surface, fg)
        .chain(steps_toward(surface, extreme))
        .find(|&well| contrast_on(well, row_grounds) >= 1.26)
        .unwrap_or(surface)
}

#[cfg(test)]
#[path = "controls_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "field_focus_tests.rs"]
mod field_focus_tests;

#[cfg(test)]
#[path = "segments_tests.rs"]
mod segments_tests;
