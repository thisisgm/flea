//! Theme inks for a 3D view: two OKLCH lightness levels and the 10% tone steps between them.

/// One encoded sRGB colour, each channel 0 to 1.
pub type Rgb = [f32; 3];

// Both ends use the same hue with this spacing in OKLCH lightness.
pub const SHADE_DROP: f32 = 0.30;
// The G-code layers under the current one ease both shades halfway to the card ground.
pub const DIM_MIX: f32 = 0.5;

/// A lit colour and its dark shade; a face picks a 10% step between them by its angle to the light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub lit: Rgb,
    pub shade: Rgb,
}

impl Ink {
    /// Use the role or material as the shade when it is too dark to shade further.
    pub fn from_lit(color: Rgb) -> Self {
        let [l, a, b] = oklab(color);
        if l < SHADE_DROP {
            Self { lit: from_oklab([l + SHADE_DROP, a, b]), shade: color }
        } else {
            Self { lit: color, shade: from_oklab([l - SHADE_DROP, a, b]) }
        }
    }

    /// Both ends eased halfway to the ground, the dimmer pair the layers below a G-code cursor draw in.
    pub fn dimmed(self, ground: Rgb) -> Self {
        Self { lit: mix(self.lit, ground, DIM_MIX), shade: mix(self.shade, ground, DIM_MIX) }
    }

    /// The tone for a face whose normal makes `light` with the light, `color-mix(lit p%, shade)` in 10% steps.
    pub fn tone(&self, light: f32) -> Rgb {
        mix(self.shade, self.lit, tone_step(light))
    }
}

/// The share of the lit end for a face lit by `light` (a dot product), rounded to a 10% step.
pub fn tone_step(light: f32) -> f32 {
    let t = ((light + 0.3) / 1.25).clamp(0., 1.);
    (t * 10.).round() / 10.
}

/// The step `tone_step` rounds to, 0 to 10 tenths, found without its libm call; `None` for a NaN light, whose tone is NaN.
pub fn tone_index(light: f32) -> Option<usize> {
    let x = ((light + 0.3) / 1.25).clamp(0., 1.) * 10.;
    if x.is_nan() {
        return None;
    }
    let whole = x as usize;
    Some(whole + usize::from(x - whole as f32 >= 0.5))
}

/// `color-mix(in srgb, a (1-t), b t)`: a straight mix of the encoded channels.
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_encoded(c: f32) -> f32 {
    let c = c.clamp(0., 1.);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1. / 2.4) - 0.055 }
}

/// Björn Ottosson's OKLab from encoded sRGB.
pub fn oklab(color: Rgb) -> [f32; 3] {
    let [r, g, b] = color.map(to_linear);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Encoded sRGB from OKLab, each channel clipped to 0 to 1.
pub fn from_oklab([l, a, b]: [f32; 3]) -> Rgb {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_,
        -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_,
        -0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
    ]
    .map(to_encoded)
}

/// A byte colour as encoded channels, the way a file's material colour arrives.
pub fn from_bytes(color: [u8; 3]) -> Rgb {
    color.map(|c| f32::from(c) / 255.)
}

/// An encoded colour as bytes, rounded.
pub fn to_bytes(color: Rgb) -> [u8; 3] {
    color.map(|c| (c.clamp(0., 1.) * 255.).round() as u8)
}

/// The roles a 3D view draws with, read from the live theme by the caller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// The card or column ground the view sits on.
    pub ground: Rgb,
    pub foreground: Rgb,
    /// The plate's 10 mm hairlines.
    pub muted: Rgb,
    /// The plate's edge.
    pub frame: Rgb,
}

impl Palette {
    /// The ground's luminance is below the foreground's: a dark theme.
    pub fn dark(&self) -> bool {
        luminance(self.ground) < luminance(self.foreground)
    }
}

fn luminance(c: Rgb) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Color, ratio};

    #[test]
    fn the_ink_ramp_separates_lit_and_shaded_faces_in_stock_themes_and_black_material() {
        let fixtures = include_str!("../../tests/fixtures/theme-golden.tsv");
        let foregrounds = fixtures.lines().filter_map(|line| {
            let mut fields = line.split('\t');
            let name = fields.next()?;
            let stop = fields.next()?;
            let key = fields.next()?;
            let value = fields.next()?;
            (stop == "14" && key == "input.colors.000007.foreground").then_some((name, value))
        });
        let mut count = 0;
        for (name, value) in foregrounds.chain([("black material", "#000000")]) {
            count += 1;
            let fg = Color::parse(value).unwrap();
            let base = [fg.r as f32, fg.g as f32, fg.b as f32];
            let ink = Ink::from_lit(base);
            // Measure the actual 8-bit endpoints written by the raster.
            let color = |rgb| {
                let [r, g, b] = to_bytes(rgb).map(|v| f64::from(v) / 255.);
                Color::rgb(r, g, b)
            };
            let measured = ratio(color(ink.lit), color(ink.shade));
            assert!(measured >= 1.5, "{name}: lit-to-shade ratio {measured}");
            let [l, a, b] = oklab(base);
            if l >= SHADE_DROP {
                assert_eq!(ink.lit, base, "{name}");
                assert_eq!(ink.shade, from_oklab([l - SHADE_DROP, a, b]), "{name}");
            } else {
                assert_eq!(ink.shade, base, "{name}");
            }
        }
        assert!(count >= 24, "stock palette coverage shrank");
    }
}
