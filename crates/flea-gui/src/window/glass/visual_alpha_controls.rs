//! Original Glassy appearance keeps its translucent file area and independent readable inks.
use super::*;

const LATTE: &str = r##"mode = "light"
accent = "#1e66f5"
selection = "#ccd0da"
muted = "#acb0be"
background = "#eff1f5"
dark_background = "#e3e4e8"
darker_background = "#d7d8dc"
lighter_background = "#dce0e8"
foreground = "#4c4f69"
dark_foreground = "#9ca0b0"
light_foreground = "#5c5f77"
bright_foreground = "#4c4f69"
red = "#d20f39"
yellow = "#df8e1d"
orange = "#d84e2b"
green = "#40a02b"
cyan = "#179299"
blue = "#1e66f5"
magenta = "#ea76cb"
brown = "#6c2715"
bright_red = "#d20f39"
bright_yellow = "#df8e1d"
bright_green = "#40a02b"
bright_cyan = "#179299"
bright_blue = "#1e66f5"
bright_magenta = "#ea76cb"
"##;

fn latte(cx: &mut TestAppContext, name: &str) -> Json {
    let fixture = install(cx, name, &[(6, "")]);
    fixture.write(&fixture.path().join("input-0"), LATTE);
    let paths: Vec<_> = (0..7)
        .map(|at| fixture.path().join(format!("input-{at}")))
        .collect();
    let snapshot =
        crate::presentation::Snapshot::glass_fixture(&paths, fixture.path().join("font-cache"));
    cx.update(|cx| snapshot.install(cx));
    let handle = launch(cx);
    draw(handle, cx);
    let value = glass_value(handle, cx);
    stop(handle, cx);
    fixture.cleanup();
    value
}

#[gpui::test]
fn glass_visual_header_uses_the_listing_ground(cx: &mut TestAppContext) {
    let value = latte(cx, "glassy-visual-header");
    let grounds = value.get("grounds").unwrap();
    assert_eq!(grounds.get("header"), grounds.get("listing"), "{value:?}");
    assert_eq!(grounds.get("header"), grounds.get("chrome"));
    assert!(grounds.get("listing").and_then(Json::as_f64).unwrap() < 255.);
}

#[gpui::test]
fn glass_visual_listing_preserves_the_translucent_file_area(cx: &mut TestAppContext) {
    let value = latte(cx, "glassy-visual-listing");
    let requested = (value
        .get("requestedListAlpha")
        .and_then(Json::as_f64)
        .unwrap()
        * 255.)
        .round();
    let measured = (value.get("listAlpha").and_then(Json::as_f64).unwrap() * 255.).round();
    assert!(
        requested < 255.,
        "the file area must remain glass: {value:?}"
    );
    assert_eq!(measured, requested, "{value:?}");
    assert_eq!(
        value
            .get("grounds")
            .unwrap()
            .get("listing")
            .and_then(Json::as_f64),
        Some(measured)
    );
}

#[test]
fn glass_visual_secondary_inks_hold_over_selected_dark_and_bright_backdrops() {
    use super::contrast_controls::{row_washes, FRAME_CONTRAST};
    use crate::window::glass::TEXT_CONTRAST;
    use flea::theme::{ratio, Color, Material};
    let core = flea::theme::Theme::resolve(LATTE, "", "", None, "monospace");
    let inputs = crate::window::glass::Inputs::resolve(LATTE, "", "", false, true);
    let inks = inputs.chrome_inks.unwrap();
    let [accent, grey, marked] = row_washes(&core.colors);
    let washes = [core.colors.foreground.alpha(0.), accent, grey, marked];
    for (at, minimum) in [
        (2, TEXT_CONTRAST),
        (3, TEXT_CONTRAST),
        (4, FRAME_CONTRAST),
        (5, FRAME_CONTRAST),
    ] {
        let ink = gpui::Rgba::from(inks[at]);
        assert_eq!(ink.a, 1.);
        let ink = Color::parse(&crate::ipc::rows::colour(inks[at])).unwrap();
        for backdrop in Material::from_colors(&core.colors, true).backdrops() {
            for plane in [core.colors.background, core.colors.surface] {
                let ground = plane
                    .alpha(inputs.wanted_alpha as f64 / 255.)
                    .over(backdrop)
                    .quantized();
                for wash in washes {
                    let ground = wash.over(ground).quantized();
                    assert!(
                        ratio(ink, ground) >= minimum,
                        "role {at} contrast {} on {:?}",
                        ratio(ink, ground),
                        ground
                    );
                }
            }
        }
    }
}

#[gpui::test]
fn glass_rail_highlight_fills_keep_the_original_palette(cx: &mut TestAppContext) {
    use crate::g2::rail_places::producer::Producer;
    use gpui::prelude::*;
    for (name, colors) in [
        (
            "rail-fill-dark",
            "background='#101315'\nforeground='#cacccc'",
        ),
        ("rail-fill-light", LATTE),
    ] {
        let fixture = install(cx, name, &[(6, "")]);
        fixture.write(&fixture.path().join("input-0"), colors);
        let paths: Vec<_> = (0..7)
            .map(|at| fixture.path().join(format!("input-{at}")))
            .collect();
        let snapshot =
            crate::presentation::Snapshot::glass_fixture(&paths, fixture.path().join("font-cache"));
        cx.update(|cx| snapshot.install(cx));
        let handle = crate::test_window::opened(cx, |cx| {
            cx.open_window(
                gpui::WindowOptions {
                    window_background: gpui::WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                },
                |window, cx| {
                    crate::window::glass::mount(
                        window,
                        gpui::WindowBackgroundAppearance::Transparent,
                        cx,
                    );
                    cx.new(|cx| {
                        let state = flea::jsondoc::parse(
                            r#"{"places":{"showHome":true,"showTrash":true}}"#,
                        )
                        .unwrap();
                        let mut producer = Producer::new(
                            Arc::new(crate::test_catalogs::english()),
                            &state,
                            "/bin/false".into(),
                            cx,
                        );
                        producer.set_polling(true, cx);
                        producer
                    })
                },
            )
        })
        .unwrap();
        let draw_rail = |cx: &mut TestAppContext| {
            cx.update_window(handle.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx);
            })
            .unwrap();
            cx.run_until_parked_with_frame();
        };
        draw_rail(cx);
        // 0402-rail-hover: the pointer's row washes only under Highlight on hover; unticked it draws nothing.
        for (hovered, wash) in [(false, true), (true, true), (true, false)] {
            handle
                .update(cx, |producer, _, cx| {
                    cx.set_global(crate::list::hover_wash::HoverWash(wash));
                    let first = producer.laid.borrow().rows[0].index;
                    let mut model = producer.model.borrow_mut();
                    model.focused = false;
                    model.lit = (!hovered).then_some(first);
                    model.hovered = hovered.then_some(first);
                    drop(model);
                    cx.notify();
                })
                .unwrap();
            draw_rail(cx);
            handle.update(cx, |producer, window, cx| {
                let theme = cx.global::<crate::palette::Theme>();
                let laid = producer.laid.borrow();
                let row = &laid.rows[0];
                assert_ne!(laid.palette.unwrap().foreground, theme.foreground, "glyph ink must remain strengthened");
                let expected = theme.foreground.opacity(if hovered { crate::list::HOVER } else { crate::controls::ROW_FOCUS });
                let scale = window.scale_factor();
                // Rail grounds stop short of the divider hair.
                let hairline = crate::list::Metrics::for_typeface(&crate::list::Typeface::omarchy_default()).hairline;
                let plates: Vec<_> = window.painted_quads().iter().filter(|quad| {
                    (quad.bounds.origin.y.as_f32() - row.rect.y * scale).abs() < 0.01
                        && (quad.bounds.size.width.as_f32() - (row.rect.width - hairline) * scale).abs() < 0.01
                        && (quad.bounds.size.height.as_f32() - row.rect.height * scale).abs() < 0.01
                }).map(|quad| quad.background.as_solid()).collect();
                if wash {
                    assert!(plates.contains(&Some(expected)), "{name}: hovered={hovered}, actual rail fill must use original foreground {expected:?}");
                } else {
                    assert_eq!(plates, Vec::new(), "{name}: unticked Highlight on hover draws nothing under the pointer");
                }
            }).unwrap();
        }
        handle
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        fixture.cleanup();
    }
}

#[test]
fn hidden_names_keep_aa_after_fading_the_lifted_mute() {
    use flea::theme::Material;

    let core = flea::theme::Theme::resolve(LATTE, "", "", None, "monospace");
    let material = Material::from_colors(&core.colors, true);
    let inputs = crate::window::glass::Inputs::resolve(LATTE, "", "", false, true);
    let inks = inputs.chrome_inks.unwrap();
    let quiet = crate::palette::color(inks[crate::window::glass::HIDDEN_NAME_SLOT]).quantized();
    let primary = crate::palette::color(inks[0]).quantized();
    assert_eq!(quiet.a, 1.);
    let contrast = material.worst(quiet, inputs.wanted_list_alpha);
    println!("Latte glass: {} = {contrast:.6}:1", quiet.hex());
    assert!(contrast >= 4.5);
    assert!(contrast < material.worst(primary, inputs.wanted_list_alpha));
}

#[gpui::test]
fn listing_hidden_name_uses_glass_only_for_the_listing_roles(cx: &mut TestAppContext) {
    use crate::{
        palette::{hidden_name_ink, Theme},
        window::glass::{self, producers::listing_hidden_name, HIDDEN_NAME_SLOT},
    };
    use gpui::WindowBackgroundAppearance;

    let mut window = cx.add_empty_window();
    window.update(|window, cx| {
        let theme = Theme {
            glass: glass::Inputs::resolve(LATTE, "", "", false, true),
            ..Theme::from_text(LATTE)
        };
        let cached = theme.glass.chrome_inks.unwrap()[HIDDEN_NAME_SLOT];
        let opaque = hidden_name_ink(theme.muted, theme.background);
        assert_ne!(cached, opaque, "the two recipes must differ");
        cx.set_global(theme);
        glass::mount(window, WindowBackgroundAppearance::Transparent, cx);
        assert_eq!(
            listing_hidden_name(theme.muted, theme.background, window, cx),
            cached
        );
        for (muted, ground) in [
            (theme.muted, theme.surface),
            (theme.metadata, theme.background),
        ] {
            assert_eq!(
                listing_hidden_name(muted, ground, window, cx),
                hidden_name_ink(muted, ground)
            );
        }
        glass::mount(window, WindowBackgroundAppearance::Opaque, cx);
        assert_eq!(
            listing_hidden_name(theme.muted, theme.background, window, cx),
            opaque
        );
    });
}
