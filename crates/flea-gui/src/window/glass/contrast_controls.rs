use crate::{
    palette,
    window::glass::{self, Inputs, MARKED_WASH, TEXT_CONTRAST},
};
use flea::{
    jsondoc::{self, Json},
    theme::{ratio, Color, Material, Theme as Core, ThemeColors, INK_HIERARCHY_CONTRAST},
};

pub(super) const FRAME_CONTRAST: f64 = 3.5;
pub(super) const STOCK_PALETTE_COUNT: usize = 23;

pub(super) fn palettes() -> Json {
    jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .expect("stock palette fixtures")
}

pub(super) fn row_washes(parts: &ThemeColors) -> [Color; 3] {
    [
        parts.accent.alpha(f64::from(crate::list::CURSOR_WASH)),
        parts.foreground.alpha(f64::from(crate::list::GREY_CURSOR)),
        parts.foreground.alpha(f64::from(MARKED_WASH)),
    ]
}

#[test]
fn glass_p1_row_contrast_and_hierarchy() {
    let palettes = palettes();
    let themes = palettes.get("palettes").expect("palette set");
    let mut contrast = Vec::new();
    let mut hierarchy = Vec::new();
    for (name, text) in themes.as_object().expect("named palettes") {
        let text = text.as_str().expect("palette text");
        let parts = Core::resolve(text, "", "", None, "monospace").colors;
        let glass = Inputs::resolve(text, "", "", false, true);
        let backdrops = Material::from_colors(&parts, true).backdrops();
        assert_eq!(backdrops.map(|color| color.hex()), ["#bfbfbf", "#000000"]);
        let inks = glass.chrome_inks.expect("automatic glass recipe");
        let [primary, muted, metadata] =
            [0, 2, 3].map(|at| crate::palette::color(inks[at]).quantized());
        let lighter = parts.foreground.luminance() > parts.background.luminance();
        let separated = [muted, metadata].into_iter().all(|quiet| {
            (primary.luminance() > quiet.luminance()) == lighter
                && ratio(primary, quiet) >= INK_HIERARCHY_CONTRAST
        });
        let [accent, grey, marked] = row_washes(&parts);
        let washes = [parts.foreground.alpha(0.), accent, grey, marked];
        let worst = washes.map(|wash| {
            let mut min = f64::INFINITY;
            for plane in [parts.background, parts.surface] {
                for backdrop in backdrops {
                    let ground = plane
                        .alpha(f64::from(glass.wanted_alpha) / 255.)
                        .over(backdrop);
                    for composite in [wash.over(ground), wash.over(ground.quantized()).quantized()]
                    {
                        for ink in [primary, muted, metadata] {
                            min = min.min(ratio(ink, composite));
                        }
                    }
                }
            }
            min
        });
        println!(
            "GLASS_P1 {name} {} {:.4} {:.4} {:.4} {:.4} {} {} {} {}",
            glass.wanted_alpha,
            worst[0],
            worst[1],
            worst[2],
            worst[3],
            primary.hex(),
            muted.hex(),
            metadata.hex(),
            separated
        );
        if worst.into_iter().any(|value| value < TEXT_CONTRAST) {
            contrast.push(name);
        }
        if !separated {
            hierarchy.push(name);
        }
        assert!(
            glass.wanted_alpha < 255,
            "{name}: automatic glass went opaque"
        );
    }
    assert!(
        contrast.is_empty() && hierarchy.is_empty(),
        "contrast failures {contrast:?}, hierarchy failures {hierarchy:?}"
    );
}

#[gpui::test]
fn glass_p1_opaque_keeps_frame_inks(cx: &mut gpui::TestAppContext) {
    let palettes = palettes();
    let themes = palettes.get("palettes").expect("palette set");
    let mut window = cx.add_empty_window();
    window.update(|window, cx| {
        glass::mount(window, gpui::WindowBackgroundAppearance::Opaque, cx);
        for (name, text) in themes.as_object().expect("named palettes") {
            let text = text.as_str().expect("palette text");
            let theme = palette::Theme::from_text(text);
            cx.set_global(palette::Theme {
                glass: Inputs::resolve(text, "", "", false, true),
                ..theme
            });
            let opaque = glass::producers::chrome_theme(window, cx);
            assert_eq!(opaque.muted_frame, theme.muted_frame, "{name}");
            assert_eq!(opaque.metadata_frame, theme.metadata_frame, "{name}");
        }
    });
}

#[test]
fn glass_p1_frames_are_quieter_than_text() {
    let palettes = palettes();
    let themes = palettes
        .get("palettes")
        .and_then(Json::as_object)
        .expect("named palettes");
    assert_eq!(themes.len(), STOCK_PALETTE_COUNT);
    for (name, text) in themes {
        let text = text.as_str().expect("palette text");
        let parts = Core::resolve(text, "", "", None, "monospace").colors;
        let material = Material::from_colors(&parts, true);
        let glass = Inputs::resolve(text, "", "", false, true);
        let inks = glass.chrome_inks.expect("automatic glass recipe");
        let [muted, metadata_frame, muted_frame] =
            [2, 4, 5].map(|at| palette::color(inks[at]).quantized());
        let worst = |ink| material.worst(ink, glass.wanted_alpha);
        let frame_contrast = worst(muted_frame);
        let text_contrast = worst(muted);
        let alpha = f64::from(glass.wanted_alpha) / 255.;
        let [accent, grey, marked] = row_washes(&parts).map(|wash| {
            [parts.background, parts.surface]
                .into_iter()
                .flat_map(|plane| {
                    material.backdrops().map(|backdrop| {
                        let floor = plane.alpha(alpha).over(backdrop);
                        ratio(muted_frame, wash.over(floor))
                            .min(ratio(muted_frame, wash.over(floor.quantized()).quantized()))
                    })
                })
                .fold(f64::INFINITY, f64::min)
        });
        if matches!(name.as_str(), "tokyo-night" | "catppuccin-latte") {
            println!(
                "GLASS_FRAME {name} ink={} plain={frame_contrast:.12}:1 worst_wash={:.12}:1 accent={accent:.12}:1 grey={grey:.12}:1 marked={marked:.12}:1",
                muted_frame.hex(),
                accent.min(grey).min(marked),
            );
        }
        assert!(
            frame_contrast >= FRAME_CONTRAST,
            "{name}: muted frame on plain glass {frame_contrast}"
        );
        for (wash, contrast) in [
            ("accent cursor", accent),
            ("grey cursor", grey),
            ("marked", marked),
        ] {
            assert!(
                contrast >= FRAME_CONTRAST,
                "{name}: muted frame on {wash} {contrast}"
            );
        }
        assert!(
            worst(metadata_frame) >= FRAME_CONTRAST,
            "{name}: metadata frame"
        );
        assert!(
            frame_contrast < text_contrast,
            "{name}: muted frame {frame_contrast} must be quieter than muted text {text_contrast}"
        );
    }
}

#[gpui::test]
fn glass_p1_empty_hero_uses_the_listing_primary(cx: &mut gpui::TestAppContext) {
    let fixture = super::install(cx, "glass-p1-hero", &[(0, DARK), (6, "")]);
    let handle = super::launch(cx);
    handle
        .update(cx, |root, _, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.panes[0]
                    .as_mut()
                    .expect("primary pane")
                    .pane
                    .state
                    .kind = crate::pane::states::Kind::Empty;
                cx.notify();
            });
        })
        .expect("shell");
    for appearance in [
        gpui::WindowBackgroundAppearance::Transparent,
        gpui::WindowBackgroundAppearance::Opaque,
    ] {
        handle
            .update(cx, |_, window, cx| {
                super::super::glass::mount(window, appearance, cx);
                window.refresh();
            })
            .expect("shell");
        super::draw(handle, cx);
        let (actual, expected) = handle
            .read_with(cx, |root, cx| {
                let theme = *cx.global::<crate::palette::Theme>();
                let expected = if appearance == gpui::WindowBackgroundAppearance::Transparent {
                    let primary = theme.glass.chrome_inks.expect("glass inks")[0];
                    assert_ne!(theme.foreground, primary);
                    primary
                } else {
                    theme.foreground
                };
                let hero = root.shell.read(cx).surfaces[0]
                    .hero
                    .as_ref()
                    .expect("empty hero")
                    .read(cx);
                (
                    hero.painted_ink.expect("the hero painted").foreground,
                    expected,
                )
            })
            .expect("shell");
        assert_eq!(actual, expected, "{appearance:?}");
    }
    super::stop(handle, cx);
    fixture.cleanup();
}

const DARK: &str = "background='#2e3440'\ndark_background='#222730'\nforeground='#d8dee9'\naccent='#81a1c1'\nmuted='#4c566a'";
