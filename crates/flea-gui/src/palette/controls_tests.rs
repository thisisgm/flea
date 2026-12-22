use super::*;
use crate::{controls::button_paint, g2::file_ops::palette::CardPalette};
use flea::ui_logic_file_ops::card::ButtonState;

pub(super) fn stock_fixture() -> flea::jsondoc::Json {
    flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap()
}

#[path = "picker_search_tests.rs"]
mod picker_search_tests;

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
        assert!(ratio(color(colors.quiet), wash) >= 3., "{bg}");
        assert!(ratio(color(colors.focus), wash) >= 3., "{bg}");
        assert!(
            ratio(color(colors.focus), color(colors.on_accent)) >= 4.5,
            "{bg}"
        );
        assert!(
            ratio(color(colors.off), wash).min(ratio(color(colors.off), ground)) >= 3.2,
            "{bg}"
        );
        assert_control_steps(theme, colors);
    }
}
#[test]
fn custom_surfaces_drive_well_and_pill_even_with_a_reference_background() {
    let steps_on = |surface| {
        let theme = Theme::from_text(&format!(
            "background='#000000'\ndark_background='#{surface}'\nforeground='#e6d6c2'\naccent='#b7abdc'"
        ));
        let colors = Colors::for_theme(theme, theme.background, theme.foreground);
        assert_control_steps(theme, colors);
        (colors.well, colors.pill)
    };
    let (first_well, first_pill) = steps_on("244559");
    let (other_well, other_pill) = steps_on("47364c");
    assert_ne!(first_well, other_well);
    assert_ne!(first_pill, other_pill);
}

fn assert_control_steps(theme: Theme, colors: Colors) {
    let well = color(colors.well);
    let pill = color(colors.pill);
    let pill_ink = color(colors.pill_ink);
    let surface = color(theme.surface);
    let fg = color(colors.fg);
    assert_eq!(
        (colors.pill, colors.pill_ink),
        (colors.focus, colors.on_accent)
    );
    let lift = ratio(pill, well);
    assert!(lift >= 3., "well {well:?}, pill {pill:?}, lift {lift}");
    assert!(ratio(well, surface) >= 1.08);
    assert_error_contrast(theme, colors);
    assert!(ratio(color(colors.idle), well) >= 4.5);
    assert!(ratio(pill_ink, pill) >= 7.);
    assert!(ratio(color(colors.hover_ink), color(colors.hover_fill)) >= 4.5);
    assert_eq!(colors.hover_fill.a, 1.);
    assert_eq!(
        color(colors.hover_fill).argb(),
        well.mix(fg, f64::from(ROW_HOVER)).quantized().argb()
    );
    assert!(ratio(fg, color(colors.field_focus)) >= 4.5);
}

fn assert_error_contrast(theme: Theme, colors: Colors) {
    let surface = color(theme.surface).quantized();
    let fg = color(theme.foreground).quantized();
    for fill in [colors.field_error, colors.field_error_focus] {
        assert!(ratio(fg, color(fill).quantized()) >= 4.5, "{theme:?}");
    }
    for alpha in [0.20, 0.24, 0.28] {
        let fill = surface.mix(color(colors.urgent).quantized(), alpha);
        let contrast = ratio(color(colors.urgent_label).quantized(), fill.quantized());
        assert!(contrast >= TEXT_RATIO, "{alpha}: {contrast}, {theme:?}");
    }
}

#[test]
fn error_contrast_clears_mid_grey_palettes() {
    for spec in [
        "background='#606060'\nforeground='#f0f0f0'\nred='#800000'",
        "background='#8c8c8c'\nforeground='#000000'\nred='#800000'",
    ] {
        let theme = Theme::from_text(spec);
        let colors = Colors::for_theme(theme, theme.background, theme.foreground);
        assert_error_contrast(theme, colors);
    }
}

#[path = "error_tests.rs"]
mod error_tests;

#[test]
fn theme_steps_follow_fallback_light_and_tinted_surfaces() {
    for spec in [
        "",
        "background='#ffffff'\ndark_background='#f9f5ed'\nforeground='#69656d'",
        "background='#1a1b26'\ndark_background='#1f2335'\nforeground='#c0caf5'",
        "background='#191724'\ndark_background='#1f1d2e'\nforeground='#e0def4'",
        "background='#161218'\ndark_background='#211825'\nforeground='#eac9b8'",
    ] {
        let theme = Theme::from_text(spec);
        assert_control_steps(
            theme,
            Colors::for_theme(theme, theme.background, theme.foreground),
        );
    }
}

#[test]
fn resting_text_wells_separate_from_inherited_card_and_dialog_surfaces() {
    use crate::{g2::file_ops::palette::CardPalette, list::Palette};

    for spec in [
        "background='#000000'\nforeground='#d0d0d4'",
        "background='#eff1f5'\nforeground='#4c4f69'",
        "background='#121826'\ndark_background='#182234'\nforeground='#d6dde8'",
    ] {
        let style = gpui::TextStyle::default();
        let theme = Theme::from_text(spec);
        let list = Palette::inherited(&style, theme);
        let inherited_card = CardPalette::from_list(&list, 0.);
        let dialog = CardPalette::from_theme(&style, theme, 8.);
        for card in [inherited_card, dialog] {
            assert_eq!(card.controls.field.a, 1.);
            assert!(
                color(card.controls.field).luminance() > color(card.surface).luminance(),
                "{spec}"
            );
        }
    }
}

#[test]
fn control_hierarchy_clears_stock_and_inherited_card_grounds() {
    use crate::g2::settings_pages::seams::Ink;
    let fixture = stock_fixture();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(palettes.len(), 23);
    let oled = (
        "OLED".into(),
        flea::jsondoc::Json::Str("background='#000000'\nforeground='#d0d0d4'".into()),
    );
    for (name, spec) in palettes.iter().chain(std::iter::once(&oled)) {
        let theme = Theme::from_text(spec.as_str().unwrap());
        let mut glass = theme.background;
        glass.a = 0.8;
        for background_color in [None, Some(glass)] {
            let style = gpui::TextStyle {
                color: theme.foreground,
                background_color,
                ..Default::default()
            };
            let list = crate::list::Palette::inherited(&style, theme);
            let settings = Ink::inherited(&style, theme);
            for (surface, c) in [
                (settings.surface, settings.controls),
                {
                    let card = CardPalette::from_theme(&style, theme, 0.);
                    (card.surface, card.controls)
                },
                {
                    let card = CardPalette::from_list(&list, 8.);
                    (card.surface, card.controls)
                },
            ] {
                let surface = color(surface).alpha(1.).quantized();
                let row = surface
                    .mix(color(c.fg).quantized(), f64::from(ROW_FOCUS))
                    .quantized();
                let (well, pill) = (color(c.well).quantized(), color(c.pill).quantized());
                assert!(
                    ratio(well, surface).min(ratio(well, row)) >= 1.15,
                    "{name}: track"
                );
                assert!(ratio(pill, well) >= 1.25, "{name}: pill");
                assert!(
                    ratio(color(c.idle).quantized(), well) >= 4.5,
                    "{name}: idle ink"
                );
                for ground in [surface, row] {
                    assert!(
                        ratio(color(c.muted).quantized(), ground) >= 4.5,
                        "{name}: helper"
                    );
                }
                for field in [c.field, c.field_focus, c.field_error, c.field_error_focus] {
                    assert!(
                        ratio(color(c.control_ink).quantized(), color(field).quantized()) >= 4.5,
                        "{name}: field ink"
                    );
                }
                for primary in [false, true] {
                    let mut previous = 1.;
                    for (hovered, pressed, focused) in [
                        (false, false, false),
                        (true, false, false),
                        (true, true, false),
                        (false, false, true),
                    ] {
                        let paint = button_paint(
                            c,
                            ButtonState {
                                primary,
                                hovered,
                                pressed,
                                focused,
                                ..Default::default()
                            },
                        );
                        let fill = color(paint.ground).quantized();
                        let weight = ratio(fill, surface);
                        assert!(
                            ratio(color(paint.label).quantized(), fill) >= 4.5,
                            "{name}: button label"
                        );
                        let bezel = (!primary && !focused).then_some((c.bezel, 1., 5., 0.));
                        assert_eq!(paint.frame(8.), bezel);
                        if !primary {
                            assert!(weight >= 1.08, "{name}: secondary plate {weight}");
                        }
                        if !focused {
                            assert!(
                                weight > previous + 0.04,
                                "{name}: button step {previous} to {weight}"
                            );
                        }
                        previous = weight;
                    }
                }
            }
        }
    }
}

#[path = "button_tests.rs"]
mod button_tests;

#[path = "stock_hig_tests.rs"]
mod stock_hig_tests;
