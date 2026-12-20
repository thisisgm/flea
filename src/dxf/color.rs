use super::CanvasStyle;

const fn hsv_level(v: u32, s: u32, h: u32) -> [u8; 3] {
    let hi = h / 60;
    let f = h % 60;
    let p = v * (100 - s) / 100;
    let q = v * (6000 - s * f) / 6000;
    let t = v * (6000 - s * (60 - f)) / 6000;
    match hi {
        0 => [v as u8, t as u8, p as u8],
        1 => [q as u8, v as u8, p as u8],
        2 => [p as u8, v as u8, t as u8],
        3 => [p as u8, q as u8, v as u8],
        4 => [t as u8, p as u8, v as u8],
        _ => [v as u8, p as u8, q as u8],
    }
}

const fn build_aci() -> [[u8; 3]; 256] {
    let mut t = [[0u8; 3]; 256];
    t[1] = [255, 0, 0];
    t[2] = [255, 255, 0];
    t[3] = [0, 255, 0];
    t[4] = [0, 255, 255];
    t[5] = [0, 0, 255];
    t[6] = [255, 0, 255];
    t[7] = [255, 255, 255];
    t[8] = [128, 128, 128];
    t[9] = [192, 192, 192];
    let levels = [255u32, 165, 127, 76, 38];
    let mut i = 10usize;
    while i < 250 {
        let hue = ((i - 10) / 10) as u32 * 15;
        let shade = ((i - 10) % 10) as u32;
        let s = if shade.is_multiple_of(2) { 100 } else { 50 };
        t[i] = hsv_level(levels[(shade / 2) as usize], s, hue);
        i += 1;
    }
    let grays = [51u8, 91, 132, 173, 214, 255];
    let mut k = 0usize;
    while k < 6 {
        t[250 + k] = [grays[k], grays[k], grays[k]];
        k += 1;
    }
    t
}

pub(super) static ACI_RGB: [[u8; 3]; 256] = build_aci();

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CadColor {
    #[default]
    ByLayer,
    ByBlock,
    Aci(u8),
    TrueColor(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Ink {
    Aci7,
    Aci(u8),
    TrueColor(u32),
}

impl Ink {
    pub(super) fn from_aci(i: u8) -> Self {
        if i == 7 || i == 0 {
            Ink::Aci7
        } else {
            Ink::Aci(i)
        }
    }
}

pub(super) fn resolve_entity(color: CadColor, layer: Ink, inherited: Option<Ink>) -> Ink {
    match color {
        CadColor::ByLayer => layer,
        CadColor::ByBlock => inherited.unwrap_or(Ink::Aci7),
        CadColor::Aci(n) => Ink::from_aci(n),
        CadColor::TrueColor(v) => Ink::TrueColor(v & 0x00FF_FFFF),
    }
}

pub(super) fn canvas_rgb(style: CanvasStyle) -> [u8; 3] {
    match style {
        CanvasStyle::DarkCad => [0x16, 0x18, 0x1D],
        CanvasStyle::LightPaper => [0xF8, 0xF9, 0xFA],
    }
}

fn linear(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(rgb: [u8; 3]) -> f64 {
    0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2])
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let la = luminance(a);
    let lb = luminance(b);
    if la >= lb {
        (la + 0.05) / (lb + 0.05)
    } else {
        (lb + 0.05) / (la + 0.05)
    }
}

fn mix(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    let f = |i: usize| (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * t).round() as u8;
    [f(0), f(1), f(2)]
}

fn lift_contrast(rgb: [u8; 3], canvas: [u8; 3]) -> [u8; 3] {
    if contrast(rgb, canvas) >= 4.5 {
        return rgb;
    }
    let target = if luminance(canvas) > 0.18 {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    };
    let mut lo = 0.0;
    let mut hi = 1.0;
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        if contrast(mix(rgb, target, mid), canvas) >= 4.6 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    mix(rgb, target, hi)
}

pub(super) fn ink_rgb(ink: Ink, style: CanvasStyle) -> [u8; 3] {
    let canvas = canvas_rgb(style);
    match ink {
        Ink::Aci7 => match style {
            CanvasStyle::DarkCad => [0xEA, 0xEC, 0xEF],
            CanvasStyle::LightPaper => [0x1B, 0x1E, 0x24],
        },
        Ink::Aci(n) => lift_contrast(ACI_RGB[usize::from(n)], canvas),
        Ink::TrueColor(v) => {
            let rgb = [
                ((v >> 16) & 0xFF) as u8,
                ((v >> 8) & 0xFF) as u8,
                (v & 0xFF) as u8,
            ];
            lift_contrast(rgb, canvas)
        }
    }
}
