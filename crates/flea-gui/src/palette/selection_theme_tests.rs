use super::*;
use crate::{palette::Theme, window::glass};
use gpui::WindowBackgroundAppearance::{Opaque, Transparent};

const NIGHT: &str = "background = \"#1a1b26\"\nforeground = \"#a9b1d6\"\naccent = \"#7aa2f7\"\n";
const GREY: &str = "background = \"#101010\"\nforeground = \"#d0d0d0\"\naccent = \"#8d8d8d\"\n";

fn marked(theme: &Theme) -> Selection {
    crate::list::Palette::inherited(&gpui::TextStyle::default(), *theme).selection
}

fn hex(ink: Hsla) -> String {
    color(ink).alpha(1.).quantized().hex()
}

fn grey(theme: &Theme) -> Hsla {
    theme.foreground.opacity(list::MARK_FILL)
}

#[test]
fn palette_selection_background_sets_the_marked_plate() {
    let text =
        format!("{NIGHT}selection_background = \"#f5e0dc\"\nselection_foreground = \"#1e1e2e\"\n");
    let theme = Theme::from_text(&text);
    assert!(theme.selection_overridden);
    let selection = marked(&theme);
    assert_eq!(hex(selection.fill), "#f5e0dc");
    assert_eq!(selection.fill.a, 1.);
    assert_ne!(selection.fill, grey(&theme));
    assert_eq!(hex(selection.ink), "#1e1e2e");
    assert_eq!(selection.icon, selection.ink);
}

#[test]
fn shell_selection_controls_override_the_palette_plate() {
    let text = format!("{NIGHT}selection_background = \"#f5e0dc\"\n");
    let shell = "[controls]\nselection-color = \"#ff0000\"\nselection-fill-alpha = 0.2\n";
    let theme = Theme::from_text(&text).with_shell_marks(&text, "", shell);
    assert!(theme.selection_overridden);
    let selection = marked(&theme);
    assert_eq!(hex(selection.fill), "#ff0000");
    assert!((selection.fill.a - 0.2).abs() < 0.011);
    assert_ne!(selection.fill, grey(&theme));
    let untouched = Theme::from_text(&text).with_shell_marks(&text, "[font]\nbase-size = 14\n", "");
    assert!(untouched.selection_overridden);
    assert_eq!(hex(marked(&untouched).fill), "#f5e0dc");
    let plain = Theme::from_text(NIGHT).with_shell_marks(NIGHT, "[font]\nbase-size = 14\n", "");
    assert!(!plain.selection_overridden);
}

#[test]
fn default_chromatic_plate_is_an_accent_wash_richer_than_the_cursor() {
    let theme = Theme::from_text(NIGHT);
    let selection = marked(&theme);
    assert_eq!(hex(selection.fill), hex(theme.accent));
    assert!(selection.fill.a > list::CURSOR_WASH + 0.03);
    assert!(selection.fill.a <= 0.3 + 0.001);
    assert_ne!(selection.fill, grey(&theme));
    let mono = Theme::from_text(GREY);
    assert_eq!(marked(&mono).fill, grey(&mono));
}

#[test]
fn a_grey_glyph_on_the_marked_plate_lifts_to_the_name_ink() {
    for text in [NIGHT, GREY] {
        let theme = Theme::from_text(text);
        let base = marked(&theme);
        let selection = Selection {
            icon: theme.muted_frame,
            ..base
        }
        .resolve(theme.background);
        let plate = color(selection.fill)
            .over(color(theme.background))
            .quantized();
        let icon = ratio(color(selection.icon).over(plate).quantized(), plate);
        assert!(icon >= NAME_CONTRAST, "{text} icon {icon}");
        let cut = ratio(color(selection.cut_icon).over(plate).quantized(), plate);
        assert!(cut >= 3. && selection.cut_icon.a < 1., "{text} cut {cut}");
    }
}

#[gpui::test]
fn marked_icons_and_edges_read_on_every_stock_plate(cx: &mut gpui::TestAppContext) {
    let stock = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let themes = stock.get("palettes").unwrap().as_object().unwrap();
    let mut window = cx.add_empty_window();
    window.update(|window, cx| {
        let mut accented = 0;
        for (name, text) in themes {
            let text = text.as_str().unwrap();
            for high_contrast in [false, true] {
                let theme = Theme {
                    high_contrast,
                    glass: glass::Inputs::resolve(text, "", "", false, true),
                    ..Theme::from_text(text)
                };
                if theme.marked != grey(&theme) {
                    accented += 1;
                    assert_eq!(hex(theme.marked), hex(theme.accent), "{name}");
                }
                cx.set_global(theme);
                for appearance in [Opaque, Transparent] {
                    glass::mount(window, appearance, cx);
                    let plane = producers::color(
                        producers::Producer::Listing,
                        theme.background,
                        window,
                        cx,
                    );
                    let selected = marked(&theme).for_window(theme.background, window, cx);
                    let (wash, edge) = Selection::stroke(plane, selected.fill, theme.accent_frame);
                    for backdrop in BACKDROP_LIMITS {
                        let base = color(plane).over(backdrop).quantized();
                        let plate = color(selected.fill).over(base).quantized();
                        let on = |ink: Hsla| ratio(color(ink).over(plate).quantized(), plate);
                        let tag = format!("{name} {appearance:?} hc={high_contrast}");
                        assert!(on(selected.icon) >= NAME_CONTRAST, "{tag} icon");
                        assert!(on(selected.ink) >= NAME_CONTRAST, "{tag} ink");
                        assert!(on(selected.cut_icon) >= 3., "{tag} cut");
                        let painted = color(wash).over(base).quantized();
                        let frame = ratio(color(edge).over(painted).quantized(), painted);
                        assert!(frame >= 3., "{tag} edge {frame}");
                    }
                }
            }
        }
        assert!(accented > 0, "chromatic stock themes take the accent plate");
    });
}

#[test]
fn desktop_accent_frame_reads_on_the_shell_marked_plate() {
    use flea::desktop_theme::{Palette, ACCENT_RATIO};
    let text = "background = \"#ffffff\"\nforeground = \"#1e1e2e\"\naccent = \"#1e66f5\"\n";
    let palette = Palette {
        text: text.into(),
        gtk: false,
        high_contrast: false,
    };
    let shell = "[controls]\nselection-color = \"#ff0000\"\nselection-fill-alpha = 0.8\n";
    let frame_on_plate = |theme: &Theme| {
        let view = color(theme.background);
        let plate = view.mix(color(theme.marked), theme.marked.a.into());
        ratio(color(theme.accent_frame), plate.quantized())
    };
    let (theme, loaded) = Theme::from_desktop_palette_with_shell(&palette, false, "", shell);
    assert!(loaded.0);
    assert_eq!(hex(theme.marked), "#ff0000");
    let fitted = frame_on_plate(&theme);
    assert!(fitted >= ACCENT_RATIO, "frame {fitted}");
    let late = Theme::from_desktop_palette(&palette, false)
        .0
        .with_shell_marks(text, "", shell);
    assert_eq!(late.marked, theme.marked);
    let stale = frame_on_plate(&late);
    assert!(stale < ACCENT_RATIO, "shell-less frame {stale}");
    assert_ne!(late.accent_frame, theme.accent_frame);
}

#[test]
fn marked_names_and_icons_read_through_translucent_compositor_glass() {
    let latte = "background = \"#eff1f5\"\nforeground = \"#4c4f69\"\naccent = \"#1e66f5\"\n";
    let glass = |ink: flea::theme::Color, wallpaper: &str| {
        let wallpaper = flea::theme::Color::parse(wallpaper).unwrap();
        ink.alpha(0.75).over(wallpaper).quantized()
    };
    for (text, lifted, wallpapers) in [
        (NIGHT, "#e1e4f1", &["#782d4b"][..]),
        (latte, "#2f3040", &["#a0788c", "#32233c"][..]),
    ] {
        let theme = Theme::from_text(text);
        let selection = marked(&theme).resolve(theme.background);
        let plate = color(selection.fill)
            .over(color(theme.background))
            .quantized();
        for ink in [selection.ink, selection.icon] {
            let solid = color(ink).quantized();
            assert!(ratio(solid, plate) >= 7.5, "{text} opaque {}", hex(ink));
            for &wallpaper in wallpapers {
                let seen = ratio(glass(solid, wallpaper), glass(plate, wallpaper));
                assert!(seen >= TARGET, "{text} over {wallpaper}: {seen}");
            }
        }
        assert_eq!(hex(selection.ink), lifted, "{text}");
    }
}

// A chooser's checked box reads on the marked plate in every stock theme, where raw accent can fade.
#[gpui::test]
fn picker_checked_box_reads_on_every_stock_marked_plate(cx: &mut gpui::TestAppContext) {
    let stock = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let themes = stock.get("palettes").unwrap().as_object().unwrap();
    let mut window = cx.add_empty_window();
    window.update(|window, cx| {
        let mut faded = 0;
        for (name, text) in themes {
            let text = text.as_str().unwrap();
            for high_contrast in [false, true] {
                let theme = Theme {
                    high_contrast,
                    glass: glass::Inputs::resolve(text, "", "", false, true),
                    ..Theme::from_text(text)
                };
                cx.set_global(theme);
                for appearance in [Opaque, Transparent] {
                    glass::mount(window, appearance, cx);
                    let mut palette =
                        crate::list::Palette::inherited(&gpui::TextStyle::default(), theme);
                    palette.selection =
                        palette.selection.for_window(palette.background, window, cx);
                    let ink = crate::controls::checkbox_fill(palette.controls, true);
                    assert_eq!(ink, palette.controls.focus, "{name}");
                    assert!(
                        ratio(color(ink), color(palette.controls.on_accent)) >= 7.,
                        "{name}"
                    );
                    let plane = producers::color(
                        producers::Producer::Listing,
                        theme.background,
                        window,
                        cx,
                    );
                    for backdrop in BACKDROP_LIMITS {
                        let base = color(plane).over(backdrop).quantized();
                        let plate = color(palette.selection.fill).over(base).quantized();
                        let on = |ink: Hsla| ratio(color(ink).over(plate).quantized(), plate);
                        let tag = format!("{name} {appearance:?} hc={high_contrast}");
                        let silhouette =
                            crate::list::picker::check_outline(&palette, plane).unwrap_or(ink);
                        assert!(
                            on(silhouette) >= NAME_CONTRAST,
                            "{tag} check {}",
                            on(silhouette)
                        );
                        faded += usize::from(on(theme.accent) < NAME_CONTRAST);
                    }
                }
            }
        }
        assert!(
            faded > 0,
            "raw accent fell under {NAME_CONTRAST} on no stock plate"
        );
    });
}

#[test]
fn stock_themes_keep_the_accent_plate_branch() {
    let stock = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let themes = stock.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(themes.len(), 23);
    for (name, text) in themes {
        let theme = Theme::from_text(text.as_str().unwrap());
        assert!(!theme.selection_overridden, "{name}");
        let palette = crate::list::Palette::inherited(&gpui::TextStyle::default(), theme);
        assert!(!palette.selection.custom, "{name}");
        let ground = color(palette.background).alpha(1.).quantized();
        let wash = palette.accent.opacity(crate::controls::MARK);
        let plate = color(wash).over(ground).quantized();
        assert!(
            ratio(plate, ground) >= 1.1,
            "{name} {}",
            ratio(plate, ground)
        );
    }
}
