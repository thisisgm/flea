use super::*;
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
