use super::{contrast, over, rgb, roles, CardPalette, Palette, TextStyle, Theme};
use crate::list::{CURSOR_WASH, GREY_CURSOR, HAIRLINE, NORMAL};
use flea::desktop_theme::{
    resolve, Desktop, PortalAppearance, ACCENT_RATIO, CONTRAST_HIGH, HIGH_CONTRAST_ACCENT_RATIO,
    SCHEME_DARK, SCHEME_LIGHT, TEXT_RATIO,
};
use gpui::{Hsla, Rgba};

// libadwaita's Adw.AccentColor RGB values, followed by arbitrary portal extremes.
const ACCENTS: [[u8; 3]; 19] = [
    [53, 132, 228],
    [33, 144, 164],
    [58, 148, 74],
    [200, 136, 0],
    [237, 91, 0],
    [230, 45, 66],
    [213, 97, 153],
    [145, 65, 172],
    [111, 131, 150],
    [0, 0, 0],
    [255, 255, 255],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [0, 255, 255],
    [255, 0, 255],
    [18, 21, 24],
    [239, 240, 241],
];

#[test]
fn all_portal_bases_and_accents_meet_the_theme_gate_without_waivers() {
    let mut checks = 0;
    for scheme in [SCHEME_DARK, SCHEME_LIGHT] {
        for contrast_mode in [0, CONTRAST_HIGH] {
            for accent in std::iter::once(None).chain(ACCENTS.map(Some)) {
                let portal = PortalAppearance {
                    scheme,
                    contrast: contrast_mode,
                    accent,
                };
                let requested = portal.contrast == CONTRAST_HIGH;
                let body = resolve(None, false, &Desktop::default(), Some(portal));
                let (theme, loaded) = Theme::from_desktop_palette(&body, false);
                assert!(loaded.0, "{portal:?}: portal palette did not load");
                assert_eq!(
                    theme.high_contrast, requested,
                    "{portal:?}: high contrast flag"
                );
                let list = Palette::inherited(&TextStyle::default(), theme);
                let card = CardPalette::from_theme(&TextStyle::default(), theme, 8.);
                let mut floor = |role: &str, ink, ground, need| {
                    checks += 1;
                    let got = contrast(ink, ground);
                    assert!(
                        got + 0.00001 >= need,
                        "{portal:?} {role}: {got:.6} < {need:.6}"
                    );
                };
                let label = format!("{portal:?}");
                roles::check(&label, theme, &list, &card, &mut floor);
                let need = if requested {
                    HIGH_CONTRAST_ACCENT_RATIO
                } else {
                    ACCENT_RATIO
                };
                for (role, ink) in [("link", theme.symlink), ("program", theme.executable)] {
                    let wash = theme.foreground.opacity(crate::controls::ROW_FOCUS);
                    let row = theme.background.blend(wash);
                    for ground in [theme.background, row] {
                        floor(role, ink, ground, 5.95);
                    }
                }
                for ground in [theme.surface, theme.background] {
                    floor("raw_portal_accent", theme.accent, ground, need);
                }
                for ground in structure_grounds(theme) {
                    floor("accent_edge", theme.accent_frame, ground, need);
                    if requested {
                        floor(
                            "high_contrast_rule",
                            theme.rule(list.foreground, HAIRLINE),
                            ground,
                            TEXT_RATIO,
                        );
                    }
                }
                if scheme == SCHEME_LIGHT {
                    check_light_inks(&label, theme, &mut floor);
                }
            }
        }
    }
    println!("PORTAL THEME CONTRAST palettes=80 checks={checks} waivers=0");
}

fn structure_grounds(theme: Theme) -> [Hsla; 7] {
    let view = theme.background;
    let composite = |ink: Hsla| {
        let [r, g, b] = over(ink, rgb(view)).map(|channel| channel as f32);
        Rgba {
            r,
            g,
            b,
            ..Rgba::from(view)
        }
        .into()
    };
    [
        view,
        theme.surface,
        theme.chrome(),
        composite(theme.foreground.opacity(NORMAL)),
        composite(theme.accent.opacity(CURSOR_WASH)),
        composite(theme.foreground.opacity(GREY_CURSOR)),
        composite(theme.marked),
    ]
}

fn check_light_inks(
    label: &str,
    theme: Theme,
    mut floor: impl FnMut(&'static str, Hsla, Hsla, f64),
) {
    let [view, sidebar, chrome, header, ..] = structure_grounds(theme);
    for ground in [view, sidebar, chrome, header] {
        for (name, ink) in [
            ("muted", theme.muted),
            ("muted_icon", theme.muted_frame),
            ("metadata", theme.metadata),
            ("metadata_icon", theme.metadata_frame),
        ] {
            floor(name, ink, ground, TEXT_RATIO);
            assert!(
                contrast(ink, ground) < contrast(theme.foreground, ground),
                "{label}: {name} is stronger than the primary ink on {ground:?}"
            );
        }
    }
}

#[test]
fn breeze_light_secondary_inks_clear_aa_on_view_sidebar_and_chrome() {
    let desktop = Desktop {
        kde: "[Colors:View]\nBackgroundNormal=255,255,255\nForegroundNormal=35,38,41\n              ForegroundInactive=112,125,138\n[Colors:Window]\nBackgroundNormal=239,240,241\n              [Colors:Selection]\nBackgroundNormal=61,174,233\n",
        kde_first: true,
        ..Desktop::default()
    };
    let body = resolve(None, false, &desktop, None);
    let (theme, loaded) = Theme::from_desktop_palette(&body, false);
    assert!(loaded.0, "Breeze Light: palette did not load");
    check_light_inks("Breeze Light", theme, |name, ink, ground, need| {
        let got = contrast(ink, ground);
        assert!(
            got >= need,
            "Breeze Light {name} on {ground:?}: {got:.6} < {need:.6}"
        );
    });
}
