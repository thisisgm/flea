use super::{
    analyze::analyze_bgra,
    matte::{apca_abs_lc, apca_y, resolve_auto, ThemeMattes},
    *,
};
use gpui::{Hsla, RenderImage};
use ResolvedBackdrop::*;

pub(super) fn profile(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> ContentProfile {
    let bytes: Vec<_> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y))
        .collect();
    analyze_bgra(&bytes, (w, h))
}

pub(super) fn resolve(profile: &ContentProfile, rgb: u32) -> ResolvedBackdrop {
    let background = gpui::rgb(rgb).into();
    resolve_auto(
        profile,
        background,
        ThemeMattes::from_background(background),
    )
}

pub(super) fn solid(rgb: u32, alpha: u8) -> [u8; 4] {
    let [_, r, g, b] = rgb.to_be_bytes();
    [b, g, r, alpha]
}

fn circle(x: u32, y: u32) -> bool {
    let (x, y) = (x as i32 - 60, y as i32 - 60);
    x * x + y * y <= 58 * 58
}

fn rounded_photo() -> ContentProfile {
    profile(400, 300, |x, y| {
        let dx = 16_u32.saturating_sub(x.min(399 - x));
        let dy = 16_u32.saturating_sub(y.min(299 - y));
        solid(0x222222, if dx * dx + dy * dy <= 256 { 255 } else { 0 })
    })
}

#[test]
fn backdrop_opaque_fast_path_and_rounded_photo_leave_the_histogram_empty() {
    for photo in [
        profile(400, 300, |_, _| solid(0x222222, 255)),
        profile(400, 300, |x, y| {
            let inside = (1..399).contains(&x) && (1..299).contains(&y);
            solid(0x222222, if inside { 255 } else { 128 })
        }),
        rounded_photo(),
    ] {
        assert!(photo.opaque);
        assert_eq!(photo.hist, [0.; 64]);
        assert_eq!(resolve(&photo, 0x222222), Theme);
    }
}

fn framed_screenshot() -> ContentProfile {
    profile(400, 300, |x, y| {
        let dx = 24_u32.saturating_sub(x.min(399 - x));
        let dy = 24_u32.saturating_sub(y.min(299 - y));
        if dx == 0 && dy == 0 {
            let text = x % 9 < 5 && y % 17 < 5;
            solid(if text { 0xd0d0d0 } else { 0x161616 }, 255)
        } else {
            solid(0x000000, (24_u32.saturating_sub(dx.max(dy)) * 3) as u8)
        }
    })
}

#[test]
fn backdrop_screenshot_shadow_is_framed_but_circular_logo_is_not() {
    let screenshot = framed_screenshot();
    assert!(!screenshot.opaque && screenshot.framed_rect);
    assert_eq!(resolve(&screenshot, 0x111111), Theme);
    let logo = profile(120, 120, |x, y| {
        solid(0, if circle(x, y) { 255 } else { 16 })
    });
    assert!(!logo.framed_rect);
    assert_eq!(resolve(&logo, 0), Light);
    let camouflaged_frame = profile(200, 200, |x, y| {
        solid(
            0,
            if (5..195).contains(&x) && (5..195).contains(&y) {
                255
            } else {
                0
            },
        )
    });
    assert!(camouflaged_frame.framed_rect);
    assert_eq!(resolve(&camouflaged_frame, 0), Light);
}

#[test]
fn backdrop_fallback_ignores_noise_and_preserves_faint_watermarks() {
    let image = |alpha| profile(64, 64, |x, y| solid(0, if x == y { alpha } else { 0 }));
    assert_eq!(resolve(&image(7), 0), Checker);
    assert_eq!(resolve(&image(13), 0), Light);
    let weighted = profile(64, 64, |x, y| {
        if x == y {
            solid(0xffffff, 255)
        } else {
            solid(0, 31)
        }
    });
    assert_eq!(resolve(&weighted, 0xffffff), Dark);
}

#[test]
fn backdrop_animation_looks_past_an_empty_lead_frame() {
    let blank = crate::image_frame::timed(image::RgbaImage::new(12, 12), std::time::Duration::ZERO)
        .unwrap();
    let mut pixels = image::RgbaImage::new(12, 12);
    for i in 0..12 {
        pixels.put_pixel(i, i, image::Rgba([0, 0, 0, 255]));
    }
    let ink = crate::image_frame::timed(pixels, std::time::Duration::ZERO).unwrap();
    let image = RenderImage::from_frames([blank.clone(), blank.clone(), blank, ink]);
    assert_eq!(resolve(&analyze(&image), 0), Light);
}

fn palettes() -> Vec<(String, Hsla, bool)> {
    let fixtures = flea::jsondoc::parse(include_str!(
        "../../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    fixtures
        .get("palettes")
        .and_then(|palettes| palettes.as_object())
        .unwrap()
        .iter()
        .map(|(name, palette)| {
            let palette = palette.as_str().unwrap();
            let background = crate::palette::Theme::from_text(palette).background;
            (
                name.clone(),
                background,
                palette.contains("mode = \"light\""),
            )
        })
        .collect()
}

#[test]
fn backdrop_stock_themes_keep_mattes_opaque_and_checker_contrast_soft() {
    let palettes = palettes();
    assert_eq!(palettes.len(), 23);
    for (name, background, _) in palettes {
        let m = ThemeMattes::from_background(background);
        let [light, dark, hi, lo] = [m.light, m.dark, m.checker_hi, m.checker_lo].map(|color| {
            assert_eq!(color.a, 1., "{name}");
            apca_y(color)
        });
        assert!(apca_abs_lc(0., light) >= 90., "{name}");
        assert!(apca_abs_lc(1., dark) >= 100., "{name}");
        assert!(apca_abs_lc(0., lo) >= 40., "{name}");
        assert!(apca_abs_lc(1., hi) >= 48., "{name}");
        assert!(apca_abs_lc(lo, hi) <= 12., "{name}");
    }
}

#[test]
fn backdrop_stock_theme_decisions_cover_artwork_and_photos() {
    let art = |ink: fn(u32, u32) -> u32| {
        profile(120, 120, |x, y| {
            solid(ink(x, y), if circle(x, y) { 255 } else { 0 })
        })
    };
    let black = art(|_, _| 0);
    let white = art(|_, _| 0xffffff);
    let mixed = art(|x, _| if x < 60 { 0 } else { 0xffffff });
    let mixed_navy = art(|x, _| if x < 60 { 0x10152a } else { 0xf4f4ed });
    let mostly_black = art(|x, _| if x < 84 { 0 } else { 0xffffff });
    let pale_yellow = art(|_, _| 0xf5e68b);
    let dark_gray = art(|_, _| 0x555555);
    let light_gray = art(|_, _| 0xd4d4d4);
    let mid_gray = art(|_, _| 0x888888);
    let sticker = art(|x, _| [0xe63946, 0xf4a261, 0x2a9d8f][x as usize % 3]);
    let cutout = art(|x, _| [0x202020, 0x888888, 0xe5e5e5][x as usize % 3]);
    let bars = art(|x, _| if x % 11 < 2 { 0 } else { 0x3465a4 });
    let icon = profile(120, 120, |x, y| solid(0, if x == y { 255 } else { 0 }));
    let watermark = profile(120, 120, |x, y| solid(0, if x == y { 13 } else { 0 }));
    let photo = rounded_photo();
    let empty = profile(32, 32, |_, _| [0; 4]);
    let opaque = profile(32, 32, |_, _| [0, 0, 0, 255]);
    let screenshot = framed_screenshot();
    let plot = profile(200, 120, |x, y| {
        if (20..180).contains(&x) && (y == 100 || y == 30) || x == 20 && (10..=100).contains(&y) {
            solid(if y == 30 { 0x3465a4 } else { 0 }, 255)
        } else {
            [0; 4]
        }
    });
    let glow = |foreground, shadow| {
        profile(120, 120, |x, y| {
            if circle(x, y) {
                solid(foreground, 255)
            } else {
                solid(shadow, 40)
            }
        })
    };
    let white_shadow = glow(0xffffff, 0);
    let black_glow = glow(0, 0xffffff);
    for (name, background, light_theme) in palettes() {
        let dark_ink = if light_theme { Theme } else { Light };
        let light_ink = if light_theme { Dark } else { Theme };
        let mattes = ThemeMattes::from_background(background);
        let mid_ink = if matches!(name.as_str(), "everforest" | "nord") {
            Light
        } else {
            Theme
        };
        for (label, profile, expected) in [
            ("black", black, dark_ink),
            ("white", white, light_ink),
            ("mixed", mixed, Checker),
            ("mixed navy", mixed_navy, Checker),
            ("mostly black", mostly_black, Checker),
            ("pale yellow", pale_yellow, light_ink),
            ("dark gray", dark_gray, dark_ink),
            ("light gray", light_gray, light_ink),
            ("empty", empty, Checker),
            ("opaque", opaque, Theme),
            ("screenshot", screenshot, Theme),
            ("plot", plot, dark_ink),
            ("bar chart", bars, dark_ink),
            ("one-pixel icon", icon, dark_ink),
            ("faint watermark", watermark, dark_ink),
            ("rounded photo", photo, Theme),
            ("mid gray", mid_gray, mid_ink),
            ("vibrant sticker", sticker, Theme),
            ("photo cutout", cutout, Theme),
            ("white with shadow", white_shadow, light_ink),
            ("black with glow", black_glow, dark_ink),
        ] {
            assert_eq!(
                resolve_auto(&profile, background, mattes),
                expected,
                "{name}: {label}"
            );
        }
    }
}
