//! Contrast scoring and opaque, theme-tinted mattes.
use super::{
    analyze::{luminance, ContentProfile, HIST_BINS},
    ResolvedBackdrop,
};
use gpui::{Hsla, Rgba};

#[derive(Clone, Copy)]
pub(super) struct ThemeMattes {
    pub(super) light: Hsla,
    pub(super) dark: Hsla,
    pub(super) checker_hi: Hsla,
    pub(super) checker_lo: Hsla,
}

impl ThemeMattes {
    pub(super) fn from_background(background: Hsla) -> Self {
        let [r, g, b] = channels(background).map(linear);
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let b = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        let chroma = a.hypot(b);
        let matte = |lightness, fraction: f32, limit: f32| {
            let tint = if chroma >= 0.004 {
                fraction.min(limit / chroma)
            } else {
                0.
            };
            from_oklab(lightness, a * tint, b * tint)
        };
        Self {
            light: matte(0.948, 0.25, 0.008),
            dark: matte(0.235, 0.35, 0.012),
            checker_hi: matte(0.735, 0.20, 0.006),
            checker_lo: matte(0.655, 0.20, 0.006),
        }
    }
}

pub(super) fn hairline(backdrop: ResolvedBackdrop, theme_hair: Hsla) -> Hsla {
    match backdrop {
        ResolvedBackdrop::Light => gpui::rgba(0x00000018).into(),
        ResolvedBackdrop::Dark => gpui::rgba(0xffffff1a).into(),
        _ => theme_hair,
    }
}

fn channels(color: Hsla) -> [f32; 3] {
    let Rgba { r, g, b, .. } = color.into();
    [r, g, b]
}

fn linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb(c: f32) -> f32 {
    let c = c.clamp(0., 1.);
    if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    }
}

fn from_oklab(lightness: f32, a: f32, b: f32) -> Hsla {
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    Rgba {
        r: srgb(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        g: srgb(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s),
        b: srgb(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
        a: 1.,
    }
    .into()
}

pub(super) fn apca_y(color: Hsla) -> f32 {
    luminance(channels(color).map(|c| c.powf(2.4)))
}

fn soft_clamp(y: f32) -> f32 {
    if y < 0.022 {
        y + (0.022 - y).powf(1.414)
    } else {
        y
    }
}

pub(super) fn apca_abs_lc(foreground: f32, background: f32) -> f32 {
    let (fg, bg) = (soft_clamp(foreground), soft_clamp(background));
    if (bg - fg).abs() < 0.0005 {
        return 0.;
    }
    let contrast = if bg > fg {
        (bg.powf(0.56) - fg.powf(0.57)) * 1.14
    } else {
        (fg.powf(0.62) - bg.powf(0.65)) * 1.14
    };
    if contrast < 0.1 {
        0.
    } else {
        (contrast - 0.027) * 100.
    }
}

const LC_FAIL: f32 = 25.;
const LC_GOOD: f32 = 40.;
const LC_CHECKER_GOOD: f32 = 35.;
const THEME_FAIL_MAX: f32 = 0.12;
const SOLID_FAIL_MAX: f32 = 0.15;
const CHECKER_FAIL_MAX: f32 = 0.25;
const FRAMED_FAIL_MIN: f32 = 0.85;
const SOLID_WIN_MARGIN: f32 = 0.05;
const SOLID_RESCUE_MARGIN: f32 = 0.10;
const CHECKER_WIN_MARGIN: f32 = 0.08;
const P50_CLEAN_GAIN: f32 = 18.;
const P50_RESCUE_GAIN: f32 = 20.;

#[derive(Default)]
struct SurfaceScore {
    fail_mass: f32,
    p50_lc: f32,
    p90_lc: f32,
}

fn score(hist: &[f32; HIST_BINS], background: f32, other_tile: Option<f32>) -> SurfaceScore {
    let mut bins = [(0_f32, 0_f32); HIST_BINS];
    let mut count = 0;
    let mut result = SurfaceScore::default();
    for (i, &weight) in hist.iter().enumerate().filter(|(_, weight)| **weight > 0.) {
        let y = ((i as f32 + 0.5) / HIST_BINS as f32).powi(2);
        let lc = apca_abs_lc(y, background);
        let lc = other_tile.map_or(lc, |other| 0.5 * (lc + apca_abs_lc(y, other)));
        if lc < LC_FAIL {
            result.fail_mass += weight;
        }
        bins[count] = (lc, weight);
        count += 1;
    }
    bins[..count].sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut mass = 0.;
    for &(lc, weight) in &bins[..count] {
        if mass < 0.5 {
            result.p50_lc = lc;
        }
        result.p90_lc = lc;
        mass += weight;
        if mass >= 0.9 {
            break;
        }
    }
    result
}

pub(super) fn resolve_auto(
    profile: &ContentProfile,
    background: Hsla,
    mattes: ThemeMattes,
) -> ResolvedBackdrop {
    use ResolvedBackdrop::*;
    if profile.opaque {
        return Theme;
    }
    if profile.empty_fg {
        return Checker;
    }
    let y_theme = apca_y(background);
    let solid = |color| score(&profile.hist, apca_y(color), None);
    let theme = score(&profile.hist, y_theme, None);
    let keep_theme = if profile.framed_rect {
        theme.fail_mass < FRAMED_FAIL_MIN || theme.p90_lc >= LC_FAIL
    } else {
        theme.fail_mass <= THEME_FAIL_MAX && theme.p50_lc >= LC_GOOD
    };
    if keep_theme {
        return Theme;
    }

    let (light, dark) = (solid(mattes.light), solid(mattes.dark));
    let prefer_light = if (light.fail_mass - dark.fail_mass).abs() > 0.02 {
        light.fail_mass < dark.fail_mass
    } else if (light.p50_lc - dark.p50_lc).abs() > 5. {
        light.p50_lc > dark.p50_lc
    } else {
        y_theme > 0.18
    };
    let (mode, best) = if prefer_light {
        (Light, light)
    } else {
        (Dark, dark)
    };
    if best.fail_mass <= SOLID_FAIL_MAX && best.p50_lc >= LC_GOOD {
        return if best.fail_mass + SOLID_WIN_MARGIN < theme.fail_mass
            || (theme.p50_lc < LC_GOOD && best.p50_lc >= theme.p50_lc + P50_CLEAN_GAIN)
        {
            mode
        } else {
            Theme
        };
    }

    let checker = score(
        &profile.hist,
        apca_y(mattes.checker_hi),
        Some(apca_y(mattes.checker_lo)),
    );
    if checker.fail_mass + CHECKER_WIN_MARGIN < best.fail_mass
        && checker.fail_mass <= CHECKER_FAIL_MAX
        && checker.p50_lc >= LC_CHECKER_GOOD
    {
        return Checker;
    }
    if best.fail_mass + SOLID_RESCUE_MARGIN < theme.fail_mass
        || (theme.p50_lc < LC_FAIL && best.p50_lc >= theme.p50_lc + P50_RESCUE_GAIN)
    {
        return mode;
    }
    Theme
}
