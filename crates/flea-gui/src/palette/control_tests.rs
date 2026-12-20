use super::Theme;

#[test]
fn empty_palette_uses_a_blue_accent_in_controls() {
    use super::{color, controls::Colors};
    use flea::theme::ratio;

    let theme = Theme::from_text("");
    let core = flea::theme::Theme::resolve("", "", "", None, "monospace");
    assert_eq!(core.colors.accent.hex(), "#7aa2f7");
    assert_eq!(color(theme.accent).quantized(), core.colors.accent);
    assert!(core.colors.accentHasHue);
    for ground in [theme.background, theme.surface] {
        assert!(ratio(color(theme.accent), color(ground)) >= 6.9);
        let colors = Colors::for_theme(theme, ground, theme.foreground);
        for fill in [colors.pill, colors.focus] {
            let fill = color(fill);
            assert!(fill.b > fill.g && fill.g > fill.r);
            assert!(ratio(fill, color(colors.on_accent)) >= 7.);
        }
    }
}

#[test]
fn fix9_control_roles_keep_the_two_oracle_palettes() {
    for (text, accent, surface) in [
        ("background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'\ndark_background='#150d0a'", 0xd28a41, 0x150d0a),
        ("background='#eff1f5'\nforeground='#4c4f69'\naccent='#1e66f5'\ndark_background='#e6e9ef'", 0x1e66f5, 0xe6e9ef),
    ] {
        let theme = Theme::parse_tokens(text).0;
        assert_eq!(theme.accent, gpui::rgb(accent).into());
        assert_eq!(theme.accent_frame, gpui::rgb(accent).into());
        assert_eq!(theme.surface, gpui::rgb(surface).into());
    }
}

fn assert_accent_roles(case: &str, text: &str, foreground: u32, accent: u32, surface: u32) {
    let theme = Theme::parse_tokens(text).0;
    assert_eq!(
        theme.foreground,
        gpui::rgb(foreground).into(),
        "foreground: {case}"
    );
    assert_eq!(
        theme.accent,
        gpui::rgb(accent).into(),
        "accent precedence: {case}"
    );
    assert_eq!(
        theme.surface,
        gpui::rgb(surface).into(),
        "surface precedence: {case}"
    );
    let rgb = |color| {
        flea::ui_logic_rail_places::tagtheme::parse(&crate::ipc::rows::colour(color)).unwrap()
    };
    let ratio = flea::ui_logic_rail_places::tagtheme::ratio_of;
    assert!(
        ratio(rgb(theme.accent_frame), rgb(theme.surface)) >= 3.,
        "frame contrast on surface: {case}"
    );
    if ratio(rgb(theme.accent), rgb(theme.surface)) >= 3. {
        assert_eq!(
            theme.accent_frame, theme.accent,
            "already legible frame: {case}"
        );
    } else {
        assert_ne!(theme.accent_frame, theme.accent, "raised frame: {case}");
    }
}

#[test]
fn accent_precedence_explicit_wins_blue_and_color4() {
    assert_accent_roles(
        "explicit accent",
        "background='#101315'\nforeground='#cacccc'\naccent='#e5a55b'\nblue='#123456'\ncolor4='#abcdef'\ndark_background='#181825'\nselection='#ffffff'",
        0xcacccc,
        0xe5a55b,
        0x181825,
    );
}

#[test]
fn accent_precedence_blue_wins_color4() {
    assert_accent_roles(
        "blue precedence",
        "background='#eff1f5'\nforeground='#4c4f69'\nblue='#1e66f5'\ncolor4='#abcdef'\nselection='#101315'",
        0x4c4f69,
        0x1e66f5,
        0xeff1f5,
    );
}

#[test]
fn accent_precedence_color4_wins_foreground() {
    assert_accent_roles(
        "color4 precedence",
        "foreground='#abcdef'\ncolor4='#123456'\nselection='#101315'",
        0xabcdef,
        0x123456,
        0x101315,
    );
}

#[test]
fn accent_precedence_custom_foreground_fallback() {
    assert_accent_roles(
        "custom foreground fallback",
        "background='#eff1f5'\nforeground='#112233'\ncolor7='#abcdef'",
        0x112233,
        0x112233,
        0xeff1f5,
    );
}

#[test]
fn accent_precedence_color7_foreground_fallback() {
    assert_accent_roles(
        "color7 foreground fallback",
        "color7='#345678'",
        0x345678,
        0x345678,
        0x181825,
    );
}

#[test]
fn band_contrast_uses_the_painted_ground_for_every_stock_theme() {
    use super::color;
    use flea::theme::ratio;

    let stock = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let mut failures = Vec::new();
    for (name, text) in stock.get("palettes").unwrap().as_object().unwrap() {
        let theme = Theme::from_text(text.as_str().unwrap());
        let header = color(theme.background)
            .mix(color(theme.foreground), crate::list::NORMAL.into())
            .quantized();
        let chrome = color(theme.chrome()).quantized();
        let style = gpui::TextStyle::default();
        let card = crate::g2::settings_pages::Ink::inherited(&style, theme);
        let palette = crate::list::Palette::inherited(&style, theme);
        let plugin = crate::g2::plugin_settings::seam::Tokens::on_surface(&palette, theme);
        assert_eq!(card.muted_frame, plugin.muted_frame);
        assert_eq!(card.accent_frame, plugin.accent_frame);
        let surface = color(theme.surface).quantized();
        for ground in [surface, color(card.hover).over(surface).quantized()] {
            for ink in [card.muted_frame, card.accent_frame] {
                let contrast = ratio(color(ink).quantized(), ground);
                if contrast < 3. {
                    failures.push(format!("{name} settings control {contrast:.3}"));
                }
            }
        }
        for (label, ground, original, drawn, floor) in [
            (
                "header",
                header,
                theme.metadata,
                super::header_ink(theme.background, theme.foreground, theme.metadata, 27.),
                4.5,
            ),
            (
                "view",
                chrome,
                theme.muted_frame,
                super::control_ink(theme.chrome(), theme.muted_frame),
                super::desktop::CONTROL_RATIO,
            ),
            (
                "surface controls",
                color(theme.surface).quantized(),
                theme.muted_frame,
                super::control_ink(theme.surface, theme.muted_frame),
                super::desktop::CONTROL_RATIO,
            ),
            (
                "small header",
                header,
                theme.metadata,
                super::header_ink(theme.background, theme.foreground, theme.metadata, 19.),
                5.6,
            ),
            (
                "small breadcrumb",
                color(theme.background).quantized(),
                theme.muted,
                super::small_label(theme.background, theme.muted),
                5.6,
            ),
        ] {
            let contrast = ratio(color(drawn).quantized(), ground);
            if contrast < floor {
                failures.push(format!("{name} {label} {contrast:.3}"));
            }
            if ratio(color(original).quantized(), ground) >= floor {
                assert_eq!(original, drawn, "{name} {label}");
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}
