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
