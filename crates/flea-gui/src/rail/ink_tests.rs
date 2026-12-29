use super::{label_ink, rail_palette};
use crate::palette::Theme;

const BOARD: &str =
    "background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'\ndark_background='#150d0a'";

#[test]
fn a_broken_favourite_label_takes_the_error_ink() {
    let palette = rail_palette(&gpui::TextStyle::default(), Theme::from_text(BOARD));
    assert_ne!(
        palette.error, palette.foreground,
        "the fixture needs two inks"
    );
    assert_eq!(
        label_ink(true, &palette),
        palette.error,
        "SidebarRow.qml: an error label uses Theme.color.error"
    );
    assert_eq!(
        label_ink(false, &palette),
        palette.foreground,
        "every other label keeps the foreground"
    );
}

// catppuccin-latte and sunset as Omarchy ships them: the two themes the muted caption was caught on.
const LATTE: &str = "background='#eff1f5'\nforeground='#4c4f69'\naccent='#1e66f5'\ndark_background='#e3e4e8'\nmuted='#acb0be'";
const SUNSET: &str = "background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'\ndark_background='#150d0a'\nmuted='#68544b'";

/// EY-401, EY-383: RailHeading.qml and SidebarRow.qml's detail draw in Theme.color.muted, never the metadata ink.
#[test]
fn ey401_rail_headings_and_row_details_take_the_muted_caption() {
    use super::{heading_ink, paint::detail_ink, RowsModel};
    for (name, text) in [("catppuccin-latte", LATTE), ("sunset", SUNSET)] {
        let theme = Theme::from_text(text);
        let palette = rail_palette(&gpui::TextStyle::default(), theme);
        assert_ne!(
            theme.muted, theme.metadata,
            "{name}: the fixture needs two inks"
        );
        assert_eq!(heading_ink(&palette), theme.muted, "{name}: rail heading");
        let model = RowsModel::default();
        assert_eq!(
            detail_ink(&model, 0, &palette),
            theme.muted,
            "{name}: row detail"
        );
    }
    let latte = rail_palette(&gpui::TextStyle::default(), Theme::from_text(LATTE));
    assert!(
        super::heading_ink(&latte).l > label_ink(false, &latte).l,
        "on a light theme the heading reads lighter than the row labels"
    );
}

/// Every stock Omarchy palette and both desktop fallbacks.
pub(super) fn mount_themes() -> Vec<(String, Theme)> {
    use flea::desktop_theme::{self, Desktop, PortalAppearance};

    let stock = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .expect("frozen palettes");
    let mut themes: Vec<(String, Theme)> = stock
        .get("palettes")
        .and_then(|palettes| palettes.as_object())
        .expect("palettes object")
        .iter()
        .map(|(name, text)| (name.clone(), Theme::from_text(text.as_str().unwrap())))
        .collect();
    assert!(themes.len() >= 23, "stock palette coverage shrank");
    for (name, scheme) in [
        ("fallback-dark", desktop_theme::SCHEME_DARK),
        ("fallback-light", desktop_theme::SCHEME_LIGHT),
    ] {
        let appearance = PortalAppearance {
            scheme,
            contrast: 0,
            accent: None,
        };
        let palette = desktop_theme::resolve(None, false, &Desktop::default(), Some(appearance));
        themes.push((name.into(), Theme::from_desktop_palette(&palette, false).0));
    }
    themes
}

#[test]
fn mount_squares_are_fitted_once_per_theme() {
    use crate::palette::{mount_inks, MOUNT_FITS};

    let themes = mount_themes();
    let [(_, first), (_, second), ..] = &themes[..] else {
        panic!("two themes")
    };
    mount_inks(first);
    let start = MOUNT_FITS.get();
    for _ in 0..10 {
        mount_inks(first);
    }
    assert_eq!(MOUNT_FITS.get(), start, "a repaint reuses the pair");
    assert_ne!(mount_inks(second), mount_inks(first));
    assert_eq!(MOUNT_FITS.get(), start + 2, "a theme switch fits again");
}

#[test]
fn mount_squares_are_green_and_neutral_grey_apart_on_every_rail_ground() {
    use super::rail_palette;
    use crate::palette::{color, mount_inks, BACKDROP_LIMITS};
    use flea::theme::ratio;

    for (name, theme) in mount_themes() {
        let [mounted, unmounted] = mount_inks(&theme).map(color);
        assert!(
            mounted.g > mounted.r && mounted.g > mounted.b,
            "{name}: {} is not green",
            mounted.hex()
        );
        let chroma = mounted.g - mounted.r.min(mounted.b);
        assert!(chroma >= 0.15, "{name}: {} is washed out", mounted.hex());
        assert_eq!(
            (unmounted.r, unmounted.b),
            (unmounted.g, unmounted.g),
            "{name}: {} is not neutral",
            unmounted.hex()
        );
        let apart = ratio(mounted, unmounted);
        println!(
            "{name}: {} {} apart {apart:.2} on {} {:.2} {:.2}",
            mounted.hex(),
            unmounted.hex(),
            color(theme.surface).hex(),
            ratio(mounted, color(theme.surface)),
            ratio(unmounted, color(theme.surface))
        );
        assert!(apart >= 1.45, "{name}: the squares are {apart} apart");
        let wash = color(rail_palette(&gpui::TextStyle::default(), theme).controls.fg);
        for ground in [theme.background, theme.surface].map(color) {
            let row = |alpha: f32| wash.alpha(alpha.into()).over(ground).quantized();
            let place = row(crate::controls::ROW_FOCUS);
            let main = row(crate::controls::CURSOR);
            let picker = color(theme.accent)
                .alpha(crate::controls::CURSOR.into())
                .over(ground)
                .quantized();
            println!(
                "{name}: grey at rest {:.2}, main cursor {:.2}, picker cursor {:.2}; green {:.2} {:.2} {:.2}",
                ratio(unmounted, ground),
                ratio(unmounted, main),
                ratio(unmounted, picker),
                ratio(mounted, ground),
                ratio(mounted, main),
                ratio(mounted, picker)
            );
            for (state, ink, under) in [
                ("mounted", mounted, ground),
                ("mounted", mounted, place),
                ("mounted", mounted, main),
                ("mounted", mounted, picker),
                ("unmounted", unmounted, ground),
                ("unmounted", unmounted, place),
                ("unmounted", unmounted, main),
                ("unmounted", unmounted, picker),
            ] {
                // Omarchy's window rule draws the focused window at 98.5% over whatever is behind it.
                let shown = BACKDROP_LIMITS.map(|behind| {
                    let [ink, under] =
                        [ink, under].map(|ink| ink.alpha(0.985).over(behind).quantized());
                    ratio(ink, under)
                });
                let contrast = shown.into_iter().fold(ratio(ink, under), f64::min);
                assert!(
                    contrast >= 3.,
                    "{name}: {state} on {} is {contrast}",
                    under.hex()
                );
            }
        }
    }
}
