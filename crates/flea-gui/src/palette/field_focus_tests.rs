use super::*;

#[test]
fn field_focus_keeps_its_plate_visible_across_palettes() {
    let stock = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = stock.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(palettes.len(), 23);
    let custom = [
        (
            "OLED",
            "background='#000000'\ndark_background='#000000'\nforeground='#bbbbc9'",
        ),
        (
            "Dark custom",
            "background='#15191c'\ndark_background='#1d242a'\nforeground='#e4d9cc'",
        ),
        (
            "Light custom",
            "background='#ffffff'\ndark_background='#fdfdfd'\nforeground='#34352c'",
        ),
    ];
    for (name, spec) in palettes
        .iter()
        .map(|(name, spec)| (name.as_str(), spec.as_str().unwrap()))
        .chain(custom)
    {
        let theme = Theme::from_text(spec);
        for theme in [
            theme,
            Theme {
                background: theme.background.opacity(0.82),
                surface: theme.surface.opacity(0.82),
                ..theme
            },
        ] {
            let colors = Colors::for_theme(theme, theme.background, theme.foreground);
            let field = color(colors.field).quantized();
            let focus = color(colors.field_focus).quantized();
            for ground in [theme.surface, theme.background] {
                let ground = color(ground).alpha(1.).quantized();
                if ground.luminance() > color(theme.foreground).luminance() {
                    assert!(focus.luminance() > 0.999);
                    assert!(field.luminance() >= color(theme.surface).luminance());
                    assert!(ratio(color(colors.focus), ground) >= 3.);
                    continue;
                }
                let separation = ratio(focus, ground);
                assert!(
                    separation >= ratio(field, ground).max(1.15),
                    "{name}: {separation}"
                );
            }
            for fill in [
                colors.field,
                colors.field_focus,
                colors.field_error,
                colors.field_error_focus,
            ] {
                assert!(
                    ratio(
                        color(colors.control_ink).quantized(),
                        color(fill).quantized()
                    ) >= TEXT_RATIO,
                    "{name}: {fill:?}"
                );
            }
        }
    }
}

#[test]
fn mid_grey_custom_fields_keep_text_and_rename_contrast() {
    for channel in 0x4eu8..=0x75 {
        let spec =
            format!("background='#{channel:02x}{channel:02x}{channel:02x}'\nforeground='#ffffff'");
        let theme = Theme::from_text(&spec);
        let colors = Colors::for_theme(theme, theme.background, theme.foreground);
        let search = color(theme.foreground).quantized();
        let rename = color(colors.fg).quantized();
        for fill in [colors.field, colors.field_focus] {
            let fill = color(fill).quantized();
            let plain = ratio(search, fill);
            let lifted = ratio(rename, fill);
            assert!(plain >= 4.5, "#{channel:02x} search {plain}");
            assert!(lifted >= 4.5, "#{channel:02x} rename {lifted}");
        }
    }
}

#[test]
fn stock_fields_keep_their_unconstrained_lifts() {
    let stock = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = stock.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(palettes.len(), 23);
    let extremes = Theme::from_text("background='#000000'\nforeground='#ffffff'");
    let dark_end = color(extremes.background).quantized();
    let light_end = color(extremes.foreground).quantized();
    for (name, spec) in palettes {
        let theme = Theme::from_text(spec.as_str().unwrap());
        let colors = Colors::for_theme(theme, theme.background, theme.foreground);
        let bg = color(theme.background).quantized();
        let surface = color(theme.surface).quantized();
        let light = contrasting(surface) == dark_end;
        if light {
            let field = surface.mix(light_end, 0.72).quantized();
            assert_eq!(color(colors.field).quantized(), field, "{name} field");
            assert_eq!(
                color(colors.field_focus).quantized(),
                light_end,
                "{name} focus"
            );
            continue;
        }
        let grounds = [surface, bg];
        let plate_ground = if bg.luminance() > surface.luminance() {
            bg
        } else {
            surface
        };
        let old = |floor| {
            steps_toward(plate_ground, light_end)
                .find(|&fill| contrast_on(fill, &grounds) >= floor)
                .unwrap_or(light_end)
        };
        assert_eq!(color(colors.field).quantized(), old(1.15), "{name} field");
        assert_eq!(
            color(colors.field_focus).quantized(),
            old(1.20),
            "{name} focus"
        );
    }
}
