use super::*;
use crate::theme::{parse_colors, ratio};

const BREEZE: &str = "[Colors:Window]\nBackgroundNormal=239,240,241\nForegroundNormal=35,38,41\n\
    [Colors:View]\nBackgroundNormal=255,255,255,255\nForegroundNormal=#232629\n\
    ForegroundInactive=112,125,138\nForegroundPositive=39,174,96\nForegroundLink=41,128,185\n\
    ForegroundNeutral=246,116,0\nForegroundNegative=218,68,83\n\
    [Colors:Selection]\nBackgroundNormal=61,174,233\n[General]\nAccentColor=#1357a6\n";
const GTK4: &str = "@define-color window_bg_color #201f25; @define-color window_fg_color #e5e1e9;";
const GTK3: &str = "@define-color theme_bg_color #ffffff; @define-color theme_fg_color #101010;";
const USER: &str = "background = '#112233'\nforeground = '#f0f0f0'\n";

fn foreground_and_ground(palette: &Palette) -> [String; 2] {
    let colors = parse_colors(&palette.text);
    ["foreground", "background"].map(|key| colors[key].hex())
}

#[test]
fn kde_native_sections_and_accent_order() {
    let text = crate::desktop_kde::colours_text(BREEZE);
    let colors = parse_colors(&text);
    for (key, hex) in [
        ("background", "#ffffff"),
        ("dark_background", "#eff0f1"),
        ("foreground", "#232629"),
        ("accent", "#1357a6"),
        ("muted", "#707d8a"),
        ("red", "#da4453"),
        ("green", "#27ae60"),
        ("cyan", "#2980b9"),
        ("yellow", "#f67400"),
    ] {
        assert_eq!(colors[key].hex(), hex, "{key}");
    }
    let dark = "[Colors:Window]\nBackgroundNormal=35,38,41\nForegroundNormal=252,252,252\n\
        [Colors:View]\nBackgroundNormal=25,28,31,500\nForegroundNormal=-1,4,5\n\
        [Colors:Selection]\nBackgroundNormal=61,174,233\n[General]\nAccentColor=256,1,2\n";
    let colors = parse_colors(&crate::desktop_kde::colours_text(dark));
    assert_eq!(colors["background"].hex(), "#232629");
    assert_eq!(colors["foreground"].hex(), "#fcfcfc");
    assert_eq!(colors["accent"].hex(), "#3daee9");
    let custom = "[Colors:View]\nBackgroundNormal=30,30,46\nBackgroundAlternate=#181825\n\
        ForegroundNormal=205,214,244\nDecorationFocus=137,180,250\n";
    let colors = parse_colors(&crate::desktop_kde::colours_text(custom));
    assert_eq!(colors["background"].hex(), "#1e1e2e");
    assert_eq!(colors["dark_background"].hex(), "#181825");
    assert_eq!(colors["accent"].hex(), "#89b4fa");
}

#[test]
fn cascade_honors_omarchy_user_and_desktop_precedence() {
    let portal = Some(PortalAppearance {
        scheme: SCHEME_LIGHT,
        contrast: CONTRAST_HIGH,
        ..PortalAppearance::default()
    });
    let mut desktop = Desktop {
        user: USER,
        kde: BREEZE,
        gtk4: [GTK4, "", ""],
        gtk3: [GTK3, ""],
        ..Desktop::default()
    };
    let omarchy = resolve(Some("omarchy"), true, &desktop, portal);
    assert_eq!(omarchy.text, "omarchy");
    assert!(!omarchy.high_contrast);
    let omarchy_gap = resolve(None, true, &desktop, portal);
    assert!(omarchy_gap.text.is_empty());
    assert!(!omarchy_gap.high_contrast);
    let user = resolve(None, false, &desktop, portal);
    assert_eq!(user.text, USER);
    assert!(!user.high_contrast);
    desktop.user = "";
    let gtk = resolve(None, false, &desktop, portal);
    assert!(gtk.gtk);
    assert!(!gtk.high_contrast);
    assert_eq!(foreground_and_ground(&gtk), ["#e5e1e9", "#201f25"]);
    assert!(is_kde("KDE:Plasma"));
    assert!(!is_kde("GNOME:KDEX"));
    desktop.kde_first = true;
    let kde = resolve(None, false, &desktop, portal);
    assert!(!kde.gtk);
    assert!(!kde.high_contrast);
    assert_eq!(foreground_and_ground(&kde), ["#232629", "#ffffff"]);
    desktop.kde = "[General]\nAccentColor=#00ff00";
    desktop.gtk4 = ["@define-color accent_color #123456;", "", ""];
    let gtk3 = resolve(None, false, &desktop, portal);
    assert!(!gtk3.high_contrast);
    assert_eq!(foreground_and_ground(&gtk3), ["#101010", "#ffffff"]);
    assert_eq!(parse_colors(&gtk3.text)["dark_background"].hex(), "#ffffff");
}

#[test]
fn portal_palette_preserves_high_contrast_preference() {
    let desktop = Desktop::default();
    let portal = PortalAppearance {
        scheme: SCHEME_LIGHT,
        ..PortalAppearance::default()
    };
    assert!(!resolve(None, false, &desktop, Some(portal)).high_contrast);
    let high = PortalAppearance {
        contrast: CONTRAST_HIGH,
        ..portal
    };
    assert!(resolve(None, false, &desktop, Some(high)).high_contrast);
}

#[test]
fn partial_or_low_contrast_css_only_tints_portal() {
    let portal = PortalAppearance {
        scheme: 2,
        ..PortalAppearance::default()
    };
    let desktop = Desktop {
        gtk4: [
            "@define-color window_bg_color #ffffff; @define-color window_fg_color #aaaaaa; \
                @define-color accent_color #c88800;",
            "",
            "",
        ],
        ..Desktop::default()
    };
    let palette = resolve(None, false, &desktop, Some(portal));
    let colors = parse_colors(&palette.text);
    assert_eq!(colors["background"].hex(), "#f6f7f9");
    assert_ne!(colors["accent"].hex(), "#c88800");
    assert_ne!(colors["accent"].hex(), "#1e66f5");
    assert!(ratio(colors["accent"], colors["dark_background"]) >= 3.0);
    let explicit = PortalAppearance {
        accent: Some([0, 0, 0]),
        ..portal
    };
    assert_eq!(
        parse_colors(&resolve(None, false, &desktop, Some(explicit)).text)["accent"],
        Color::BLACK
    );
    assert!(resolve(None, false, &desktop, None).text.is_empty());
}

#[test]
fn settings_hints_and_cache_preserve_dark_default() {
    let default = Desktop::default();
    for portal in [None, Some(PortalAppearance::default())] {
        let palette = resolve(None, false, &default, portal);
        assert!(palette.text.is_empty());
        assert!(!palette.high_contrast);
    }
    let dark = "[Settings]\ngtk-application-prefer-dark-theme=1";
    let light = "[Settings]\ngtk-application-prefer-dark-theme=false";
    let desktop = Desktop {
        settings: ["", light],
        ..Desktop::default()
    };
    let palette = resolve(None, false, &desktop, None);
    assert_eq!(foreground_and_ground(&palette), ["#1e2229", "#f6f7f9"]);
    assert!(!palette.high_contrast);
    let desktop = Desktop {
        settings: [dark, light],
        ..Desktop::default()
    };
    assert_eq!(
        foreground_and_ground(&resolve(None, false, &desktop, None)),
        ["#d4d7da", "#101315"]
    );
    for value in [
        PortalAppearance::default(),
        PortalAppearance {
            scheme: 2,
            accent: Some([200, 136, 0]),
            contrast: 1,
        },
    ] {
        assert_eq!(
            PortalAppearance::from_cache(&value.cache_text()),
            Some(value)
        );
    }
    for malformed in [
        "flea-portal-appearance 2\nscheme=2\ncontrast=1\n",
        "flea-portal-appearance 1\nscheme=5\ncontrast=1\n",
        "flea-portal-appearance 1\nscheme=2\ncontrast=1\naccent = '#12'",
        "flea-portal-appearance 1\nscheme=2\n",
    ] {
        assert_eq!(PortalAppearance::from_cache(malformed), None);
    }
}

#[test]
fn a_complete_gtk_sheet_raises_its_accent_against_the_view() {
    let desktop = Desktop {
        gtk4: ["@define-color window_bg_color #ffffff; @define-color window_fg_color #000000; @define-color accent_color #ffff00;", "", ""],
        ..Desktop::default()
    };
    let colors = crate::theme::parse_colors(&resolve(None, false, &desktop, None).text);
    let accent = colors["accent"];
    assert_ne!(accent.hex(), "#ffff00");
    assert!(crate::theme::ratio(accent, colors["background"]) >= ACCENT_RATIO);
}
