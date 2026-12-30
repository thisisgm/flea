use super::{
    contrast_on, ensure_ratio, ink_on, ratio, role, steps_toward, Color, Hsla, Segments, TEXT_RATIO,
};

const WELL_RATIO: f64 = 1.12;
const WELL_ROW_RATIO: f64 = 1.08;
const DARK_THUMB_INK_RATIO: f64 = 5.2;
const DARK_THUMB_WELL_RATIO: f64 = 3.12;
const IDLE_INK_RATIO: f64 = 6.8;

impl Segments {
    pub(super) fn resolve(
        surface: Color,
        fg: Color,
        bright: Color,
        light: bool,
        high_contrast: bool,
    ) -> Self {
        if high_contrast {
            return Self::stamp(surface, fg, bright, light);
        }
        let mix = |from: Color, to, amount| from.mix(to, amount).quantized();
        let extreme = if light { Color::BLACK } else { Color::WHITE };
        let row = mix(surface, fg, 0.08);
        let ceiling = surface.luminance().min(row.luminance());
        let separates =
            |well| ratio(well, surface) >= WELL_RATIO && ratio(well, row) >= WELL_ROW_RATIO;
        let carved = steps_toward(surface, Color::BLACK)
            .find(|&well| well.luminance() < ceiling && separates(well));
        let well = carved.unwrap_or_else(|| {
            steps_toward(row, fg)
                .find(|&well| separates(well))
                .unwrap_or(fg)
        });
        let (well, thumb) = if light {
            let thumb = steps_toward(surface, Color::WHITE)
                .find(|&thumb| ratio(thumb, well) >= 1.50)
                .unwrap_or(Color::WHITE);
            (well, thumb)
        } else {
            let fit = |well| {
                let from = if carved.is_some() { row } else { well };
                let fits = |&thumb: &Color| {
                    thumb.luminance() > surface.luminance().max(well.luminance())
                        && ratio(thumb, well) >= DARK_THUMB_WELL_RATIO
                        && ratio(thumb, row) >= 1.30
                        && contrast_on(Color::WHITE, &[thumb, mix(thumb, well, 0.20)])
                            >= DARK_THUMB_INK_RATIO
                };
                if ratio(Color::WHITE, well) < DARK_THUMB_INK_RATIO * DARK_THUMB_WELL_RATIO {
                    return None;
                }
                steps_toward(from, fg)
                    .chain(steps_toward(fg, Color::WHITE))
                    .chain((1..=512).map(|step| mix(from, fg, f64::from(step) / 512.)))
                    .find(fits)
                    .map(|thumb| (well, thumb))
            };
            // Keep the well lifted above the card when lifting it above the row exhausts the contrast budget.
            let fitted = fit(well).or_else(|| {
                steps_toward(surface, row)
                    .filter(|&well| ratio(well, surface) >= WELL_RATIO)
                    .find_map(fit)
            });
            let Some(fitted) = fitted else {
                return Self::stamp(surface, fg, bright, light);
            };
            fitted
        };
        let thumb_press = mix(thumb, well, 0.20);
        let thumb_ink = ink_on(
            if light { fg } else { bright },
            extreme,
            &[thumb, thumb_press],
            if light { 7.05 } else { DARK_THUMB_INK_RATIO },
        );
        let hover = mix(well, fg, 0.10);
        let press = mix(well, fg, 0.18);
        let idle = ink_on(
            mix(well, fg, if light { 0.85 } else { 0.78 }),
            extreme,
            &[well, hover],
            IDLE_INK_RATIO,
        );
        let [ghost, ghost_ink, off_ink] = Self::disabled(well, thumb, idle, extreme);
        Self {
            well: role(well),
            thumb: role(thumb),
            thumb_ink: role(thumb_ink),
            idle: role(idle),
            hover: role(hover),
            press: role(press),
            hover_ink: role(ink_on(fg, extreme, &[hover, press], 7.05)),
            thumb_press: role(thumb_press),
            ghost,
            ghost_ink,
            off_ink,
        }
    }

    fn disabled(well: Color, thumb: Color, idle: Color, extreme: Color) -> [Hsla; 3] {
        let seed = well.mix(thumb, 0.40).quantized();
        let ghost = std::iter::once(seed)
            .chain(steps_toward(seed, thumb))
            .find(|&ghost| ratio(ghost, well) >= 1.15)
            .unwrap_or(thumb);
        let ink = ink_on(well.mix(idle, 0.80).quantized(), extreme, &[ghost], 3.4);
        let off = ink_on(well.mix(idle, 0.55).quantized(), extreme, &[well], 3.45);
        [role(ghost), role(ink), role(off)]
    }

    fn stamp(surface: Color, fg: Color, bright: Color, light: bool) -> Self {
        let mix = |from: Color, to, amount| from.mix(to, amount).quantized();
        let seed = mix(surface, Color::BLACK, if light { 0.045 } else { 0.17 });
        let well = std::iter::once(seed)
            .chain(steps_toward(seed, Color::BLACK))
            .find(|&well| ratio(well, surface) >= WELL_RATIO)
            .or_else(|| {
                steps_toward(surface, Color::WHITE).find(|&well| ratio(well, surface) >= WELL_RATIO)
            })
            .unwrap_or(surface);
        let (extreme, ink_seed, weight, label_floor) = if light {
            (Color::BLACK, mix(surface, Color::WHITE, 0.65), 0.78, 5.35)
        } else {
            (Color::WHITE, well, 0.70, 7.10)
        };
        let seed = mix(surface, fg, weight);
        let label_floor = ratio(extreme, ink_seed).min(label_floor);
        let thumb = std::iter::once(seed)
            .chain(steps_toward(seed, fg))
            .chain(steps_toward(fg, extreme))
            .find(|&fill| ratio(fill, well) >= 3.02 && ratio(fill, ink_seed) >= label_floor)
            .unwrap_or(extreme);
        let thumb_ink = ensure_ratio(ink_seed, thumb, TEXT_RATIO);
        let thumb_press = mix(thumb, extreme, 0.28);
        let idle = ink_on(
            mix(well, fg, if light { 0.90 } else { 0.80 }),
            extreme,
            &[well],
            IDLE_INK_RATIO,
        );
        let [ghost, ghost_ink, off_ink] = Self::disabled(well, thumb, idle, extreme);
        let hover = mix(well, fg, 0.09);
        let press = mix(well, fg, 0.20);
        Self {
            well: role(well),
            thumb: role(thumb),
            thumb_ink: role(thumb_ink),
            idle: role(idle),
            hover: role(hover),
            hover_ink: role(ink_on(bright, extreme, &[hover, press], TEXT_RATIO)),
            press: role(press),
            thumb_press: role(thumb_press),
            ghost,
            ghost_ink,
            off_ink,
        }
    }
}
