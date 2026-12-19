use super::*;
use crate::{controls::button_paint, g2::file_ops::palette::CardPalette};
use flea::ui_logic_file_ops::card::ButtonState;

fn stock_fixture() -> flea::jsondoc::Json {
    flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap()
}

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
        assert!(
            ratio(color(colors.focus), color(colors.quiet)) >= 3.15,
            "{bg}"
        );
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
    let lift = ratio(pill, well);
    assert!(
        (1.25..=2.).contains(&lift),
        "well {well:?}, pill {pill:?}, lift {lift}"
    );
    assert!(ratio(well, surface) >= 1.08);
    if fg.luminance() < surface.luminance() {
        assert!(well.luminance() >= 0.58, "{well:?}");
        assert!(pill.luminance() >= 0.9 && pill_ink.luminance() < well.luminance());
    } else {
        assert!(pill.luminance() <= 0.12, "{pill:?}");
        assert!(pill_ink.luminance() > pill.luminance());
        assert!(color(colors.field_focus).luminance() >= color(colors.field).luminance());
    }
    assert_error_contrast(theme, colors);
    assert!(ratio(color(colors.idle), well) >= 4.5);
    assert!(ratio(pill_ink, pill) >= 4.5);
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

#[test]
fn stock_error_fields_keep_their_tint_on_theme_and_glass_grounds() {
    let stock = stock_fixture();
    let palettes = stock.get("palettes").unwrap().as_object().unwrap();
    for (name, spec) in palettes {
        let theme = Theme::from_text(spec.as_str().unwrap());
        let cases = field_ground_cases(theme);
        assert_error_contrast(theme, cases[0].1);
        let visible_focus = matches!(name.as_str(), "rose-pine" | "catppuccin-latte");
        for (ground, colors) in cases {
            assert_error_fields(&format!("{name} {ground}"), colors, false, visible_focus);
        }
    }
}

#[test]
fn tight_headroom_keeps_a_visible_error_tint() {
    for (bg, fg) in [
        ("000000", "808080"),
        ("f0f0f0", "626262"),
        ("000000", "878787"),
        ("f0f0f0", "5b5b5b"),
    ] {
        let theme = Theme::from_text(&format!(
            "background='#{bg}'\ndark_background='#{bg}'\nforeground='#{fg}'\nred='#800000'"
        ));
        for (ground, colors) in field_ground_cases(theme) {
            assert_error_fields(&format!("{bg}/{fg} {ground}"), colors, true, true);
        }
    }
}

fn field_ground_cases(theme: Theme) -> [(&'static str, Colors); 2] {
    let standard = Colors::for_theme(theme, theme.background, theme.foreground);
    let mut ground = theme.background;
    ground.a = 0.8;
    let glass_style = gpui::TextStyle {
        color: theme.foreground,
        background_color: Some(ground),
        ..gpui::TextStyle::default()
    };
    let glass = crate::list::Palette::inherited(&glass_style, theme).controls;
    [("theme", standard), ("Glass", glass)]
}

fn assert_error_fields(label: &str, colors: Colors, visible_rest: bool, visible_focus: bool) {
    let fg = color(colors.fg).quantized();
    for (state, base, fill, visible) in [
        ("resting", colors.field, colors.field_error, visible_rest),
        (
            "focused",
            colors.field_focus,
            colors.field_error_focus,
            visible_focus,
        ),
    ] {
        assert_eq!(fill.a, 1., "{label} {state}");
        let (base, fill) = (color(base).quantized(), color(fill).quantized());
        let contrast = ratio(fg, fill);
        assert!(contrast >= TEXT_RATIO, "{label} {state}: {contrast}");
        assert_ne!(fill, base, "{label} {state}");
        if visible {
            let delta = [fill.r - base.r, fill.g - base.g, fill.b - base.b];
            let max_delta = delta.into_iter().map(f64::abs).fold(0., f64::max);
            let redder = delta[0] > delta[1].min(delta[2]);
            assert!(
                redder && (max_delta * 255.).round() >= 4.,
                "{label} {state}: {delta:?}"
            );
        }
    }
}

#[test]
fn error_fill_preserves_a_passing_wash_and_handles_near_identical_colors() {
    let parse = |hex| Color::parse(hex).unwrap();
    let field = parse("#181818");
    let error = parse("#d04c55");
    assert_eq!(
        error_fill(field, error, parse("#ffffff")),
        field.mix(error, 0.12).quantized()
    );
    for (field, error, fg) in [
        ("#000000", "#010000", "#767676"),
        ("#ffffff", "#fffefe", "#757575"),
        ("#161616", "#171616", "#808080"),
        ("#e0e0e0", "#e0dfdf", "#626262"),
    ] {
        let (field, error, fg) = (parse(field), parse(error), parse(fg));
        let fill = error_fill(field, error, fg).quantized();
        assert_ne!(fill, field);
        let contrast = ratio(fg, fill);
        assert!(contrast >= TEXT_RATIO, "{field:?} {error:?} {fill:?}");
    }
}

#[test]
fn theme_steps_follow_light_and_tinted_surfaces() {
    for spec in [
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
fn resting_text_wells_separate_from_change_icon_and_dialog_surfaces() {
    use crate::{g2::file_ops::palette::CardPalette, list::Palette};

    for spec in [
        "background='#000000'\nforeground='#d0d0d4'",
        "background='#eff1f5'\nforeground='#4c4f69'",
        "background='#121826'\ndark_background='#182234'\nforeground='#d6dde8'",
    ] {
        let style = gpui::TextStyle::default();
        let theme = Theme::from_text(spec);
        let list = Palette::inherited(&style, theme);
        let icon_card = CardPalette::from_list(&list, 0.);
        let dialog = CardPalette::from_theme(&style, theme, 8.);
        for card in [icon_card, dialog] {
            assert_eq!(card.controls.field.a, 1.);
            assert!(
                ratio(color(card.controls.field), color(card.surface)) >= 1.15,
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
                let well = color(c.well).quantized();
                let pill = color(c.pill).quantized();
                assert!(
                    ratio(well, surface).min(ratio(well, row)) >= 1.15,
                    "{name}: track"
                );
                let pill_weight = ratio(pill, well).max(ratio(pill, surface));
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
                        assert!(weight >= 1.15, "{name}: button plate {weight}");
                        if primary {
                            assert!(
                                weight > pill_weight,
                                "{name}: button {weight}, pill {pill_weight}"
                            );
                        }
                        if !focused || !primary {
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

#[test]
fn mid_grey_primary_states_keep_distinct_fills_and_readable_labels() {
    for (bg, ink) in [("808080", "000000"), ("7f7f7f", "ffffff")] {
        let theme = Theme::from_text(&format!(
            "background='#{bg}'\nforeground='#{ink}'\naccent='#{ink}'"
        ));
        let colors = Colors::for_theme(theme, theme.background, theme.foreground);
        let mut state = ButtonState {
            primary: true,
            ..Default::default()
        };
        let steps = [(false, false), (true, false), (true, true)];
        let [rest, hover, press] = steps.map(|(hovered, pressed)| {
            (state.hovered, state.pressed) = (hovered, pressed);
            let paint = button_paint(colors, state);
            let fill = color(paint.ground).quantized();
            assert!(ratio(color(paint.label).quantized(), fill) >= 4.5);
            ratio(fill, color(theme.surface).quantized())
        });
        assert!(
            rest < hover && hover < press,
            "{bg}/{ink}: {rest}, {hover}, {press}"
        );
    }
}

#[test]
fn unchanged_catppuccin_cards_keep_both_control_palettes_hot() {
    let stock = stock_fixture();
    let spec = stock.get("palettes").unwrap().get("catppuccin").unwrap();
    let theme = Theme::from_text(spec.as_str().unwrap());
    let style = gpui::TextStyle::default();
    CACHE.with_borrow_mut(|cache| *cache = [None; 4]);
    RESOLVES.set(0);
    let warm = CardPalette::from_theme(&style, theme, 0.);
    assert_eq!(RESOLVES.get(), 2);
    for _ in 1..10 {
        assert_eq!(CardPalette::from_theme(&style, theme, 0.), warm);
    }
    assert_eq!(RESOLVES.get(), 2);
}
