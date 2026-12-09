use super::{contrast, roles, CardPalette, Palette, TextStyle, Theme};
use flea::desktop_theme::{resolve, Desktop, PortalAppearance};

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
    for scheme in [1, 2] {
        for high_contrast in [0, 1] {
            for accent in std::iter::once(None).chain(ACCENTS.map(Some)) {
                let state = PortalAppearance {
                    scheme,
                    contrast: high_contrast,
                    accent,
                };
                let body = resolve(None, false, &Desktop::default(), Some(state)).text;
                let (theme, loaded) = Theme::from_text_observed(&body);
                assert!(loaded.0);
                let list = Palette::inherited(&TextStyle::default(), theme);
                let card = CardPalette::from_theme(&TextStyle::default(), theme, 8.);
                let mut floor = |role: &str, ink, ground, need| {
                    checks += 1;
                    let got = contrast(ink, ground);
                    assert!(
                        got + 0.00001 >= need,
                        "{state:?} {role}: {got:.6} < {need:.6}"
                    );
                };
                roles::check(theme, &list, &card, &mut floor);
                let need = if high_contrast == 1 { 4.5 } else { 3.0 };
                for ground in [theme.surface, theme.background] {
                    floor("raw_portal_accent", theme.accent, ground, need);
                }
            }
        }
    }
    println!("PORTAL THEME CONTRAST palettes=80 checks={checks} waivers=0");
}
