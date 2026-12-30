use super::{tests::stock_fixture, *};
use crate::g2::file_ops::palette::CardPalette;

#[test]
fn segmented_track_contrast_clears_all_stock_palettes_and_fallback() {
    let fixture = stock_fixture();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(palettes.len(), 23);
    let themes = palettes
        .iter()
        .map(|(name, spec)| (name.as_str(), Theme::from_text(spec.as_str().unwrap())))
        .chain([("fallback", Theme::default())]);
    let rgb = |ink| color(ink).quantized();
    for (name, mut theme) in themes {
        for high_contrast in [false, true] {
            theme.high_contrast = high_contrast;
            let settings = Colors::for_theme(theme, theme.background, theme.foreground);
            let dialog = CardPalette::from_theme(&gpui::TextStyle::default(), theme, 0.);
            for (surface, colors) in [(theme.surface, settings), (dialog.surface, dialog.controls)]
            {
                let track = colors.segments;
                let surface = rgb(surface);
                let fg = rgb(colors.fg);
                let row = surface.mix(fg, 0.08).quantized();
                let light = super::contrasting(surface).luminance() == 0.;
                let well = rgb(track.well);
                let thumb = rgb(track.thumb);
                let thumb_ink = rgb(track.thumb_ink);
                let ghost = rgb(track.ghost);
                let idle = rgb(track.idle);
                assert!(
                    ratio(well, surface) >= 1.12,
                    "{name}: well on card is {:.3}:1",
                    ratio(well, surface)
                );
                if !high_contrast {
                    let carved = well.luminance() < surface.luminance().min(row.luminance())
                        && ratio(well, surface).min(ratio(well, row)) >= 1.08;
                    // The contrast against zero luminance uses the WCAG luminance offset.
                    let room_below_surface = (surface.luminance() + 0.05) / 0.05;
                    let lifted =
                        room_below_surface < 1.12 && well.luminance() > surface.luminance();
                    assert!(
                        carved || lifted,
                        "{name}: invalid well {} over {}/{}",
                        well.hex(),
                        surface.hex(),
                        row.hex()
                    );
                    assert!(
                        thumb.luminance() > well.luminance().max(surface.luminance()),
                        "{name}: thumb must lift"
                    );
                    assert_eq!(
                        thumb_ink.luminance() < thumb.luminance(),
                        light,
                        "{name}: selected text inverted"
                    );
                    assert_eq!(
                        fg.luminance() < surface.luminance(),
                        light,
                        "{name}: foreground polarity"
                    );
                    assert!(
                        ratio(idle, rgb(track.hover)) >= 6.8,
                        "{name}: idle on hover"
                    );
                    let thin_glyph = well.mix(idle, 0.85).quantized();
                    assert!(
                        ratio(thin_glyph, well) >= 5.0,
                        "{name}: simulated thin-glyph idle contrast {:.3}:1 < 5.0",
                        ratio(thin_glyph, well)
                    );
                }
                let ink_floor = if !light && !high_contrast { 5.2 } else { 4.5 };
                for (ink, fill, floor) in [
                    (thumb_ink, thumb, ink_floor),
                    (
                        thumb,
                        well,
                        if high_contrast {
                            3.0
                        } else if light {
                            1.40
                        } else {
                            3.12
                        },
                    ),
                    (idle, well, 6.8),
                    (rgb(track.hover_ink), rgb(track.hover), 4.5),
                    (rgb(track.hover_ink), rgb(track.press), 4.5),
                    (thumb_ink, rgb(track.thumb_press), ink_floor),
                    (ghost, well, 1.15),
                    (rgb(track.ghost_ink), ghost, 3.4),
                    (rgb(track.off_ink), well, 3.),
                    (rgb(colors.disabled_ink), surface, 3.),
                ] {
                    assert_eq!(fill.a, 1., "{name}: translucent fill");
                    assert!(
                        ratio(ink, fill) >= floor,
                        "{name} (high contrast {high_contrast}): {} on {} has {:.3}:1, needs {floor}",
                        ink.hex(),
                        fill.hex(),
                        ratio(ink, fill)
                    );
                }
                if !high_contrast
                    && matches!(name, "catppuccin-latte" | "tokyo-night" | "vantablack")
                {
                    eprintln!(
                        "{name}: surface {}, row {}, well {}, thumb {}, ink {}; well/card {:.3}, well/row {:.3}, thumb/well {:.3}, ink rest/press {:.3}/{:.3}, ghost/well {:.3}, ghost ink {:.3}",
                        surface.hex(), row.hex(), well.hex(), thumb.hex(), thumb_ink.hex(), ratio(well, surface),
                        ratio(well, row), ratio(thumb, well), ratio(thumb_ink, thumb),
                        ratio(thumb_ink, rgb(track.thumb_press)), ratio(ghost, well), ratio(rgb(track.ghost_ink), ghost),
                    );
                }
            }
        }
    }
}

#[test]
fn disabled_tokens_clear_real_desktop_fallbacks() {
    use flea::desktop_theme::{
        self, Desktop, PortalAppearance, CONTRAST_HIGH, SCHEME_DARK, SCHEME_LIGHT,
    };
    for scheme in [SCHEME_DARK, SCHEME_LIGHT] {
        for contrast in [0, CONTRAST_HIGH] {
            let fallback = desktop_theme::resolve(
                None,
                false,
                &Desktop::default(),
                Some(PortalAppearance {
                    scheme,
                    contrast,
                    accent: None,
                }),
            );
            let (theme, _) = Theme::from_desktop_palette(&fallback, false);
            let dialog = CardPalette::from_theme(&gpui::TextStyle::default(), theme, 0.);
            let controls = Colors::for_theme(theme, theme.background, theme.foreground);
            for (paint, ground) in [
                (controls, theme.background),
                (controls, theme.surface),
                (dialog.controls, dialog.surface),
            ] {
                for (ink, fill) in [
                    (paint.disabled_ink, ground),
                    (paint.segments.off_ink, paint.segments.well),
                ] {
                    assert_eq!(ink.a, 1.);
                    assert!(
                        ratio(color(ink).quantized(), color(fill).quantized()) >= 3.,
                        "{scheme} {contrast}"
                    );
                }
            }
        }
    }
}
