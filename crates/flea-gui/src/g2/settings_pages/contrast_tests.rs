//! Exercise the real heading styles and the segmented control raster, including mirrored cells.
use super::{geometry_tests::settings_in, panel::Press, Ink, SettingsView};
use crate::palette::{color, Theme};
use flea::theme::{ratio, Color};
use gpui::{px, size, AppContext, Styled, TestAppContext};

fn themes() -> [Theme; 2] {
    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap();
    ["tokyo-night", "catppuccin-latte"]
        .map(|name| Theme::from_text(palettes.get(name).unwrap().as_str().unwrap()))
}

#[test]
fn greyed_row_icons_stay_visible_and_dimmer_than_enabled_ones() {
    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    let mut grounds = [0; 2];
    for (name, palette) in palettes {
        let theme = Theme::from_text(palette.as_str().unwrap());
        let resting = Ink::inherited(&Default::default(), theme);
        let surface = color(resting.surface).quantized();
        grounds[usize::from(surface.luminance() > 0.179)] += 1;
        for ink in [resting, resting.focused_row()] {
            let contrast = |ink: Ink| ratio(color(ink.muted_frame).quantized(), surface);
            let (enabled, greyed) = (contrast(ink), contrast(ink.greyed()));
            eprintln!("{name} enabled {enabled:.2} greyed {greyed:.2}");
            assert!(greyed >= 3., "{name}: greyed icon at {greyed:.2}");
            assert!(greyed < enabled, "{name}: {greyed:.2} against {enabled:.2}");
        }
    }
    assert!(grounds.iter().all(|themes| *themes > 0), "{grounds:?}");
}

#[test]
fn focused_row_defers_tag_palette_lift_until_tag_row_paints() {
    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    for (name, palette) in palettes {
        let theme = Theme::from_text(palette.as_str().unwrap());
        let resting = Ink::inherited(&Default::default(), theme);
        assert_eq!(
            resting.focused_row().tags,
            resting.tags,
            "{name}: focused_row() must defer tag lifting until a focused tag row paints"
        );
    }
}

#[test]
fn focused_tag_swatches_clear_three_to_one_and_stay_distinct_across_all_stock_themes() {
    use super::seams::FOCUSED_TAG_CONTRAST;
    use flea::ui_logic_rail_places::tagtheme::{oklab_distance, DISTINCT_OKLAB, ROLES};

    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    assert!(palettes.len() >= 23, "stock palette coverage shrank");
    let mut saw_latte = false;
    let mut saw_tokyo = false;
    for (name, palette) in palettes {
        let theme = Theme::from_text(palette.as_str().unwrap());
        let resting = Ink::inherited(&Default::default(), theme);
        assert_eq!(
            resting.tags, theme.tag_menu_inks,
            "{name}: resting tag inks must stay untouched"
        );
        let focused_tags = resting.focused_tags();
        let ground = color(resting.foreground.opacity(crate::controls::ROW_FOCUS))
            .over(color(resting.surface))
            .quantized();
        let resting_hex: Vec<String> = resting
            .tags
            .iter()
            .map(|ink| color(*ink).quantized().hex())
            .collect();
        let lifted_hex: Vec<String> = focused_tags
            .iter()
            .enumerate()
            .map(|(slot, ink)| {
                let c = color(*ink).quantized();
                let cr = ratio(c, ground);
                assert!(
                    cr >= FOCUSED_TAG_CONTRAST,
                    "{name} {}: focused tag swatch {} on {} contrast {cr:.3} < {FOCUSED_TAG_CONTRAST}",
                    ROLES[slot],
                    c.hex(),
                    ground.hex()
                );
                c.hex()
            })
            .collect();
        for i in 0..lifted_hex.len() {
            for j in (i + 1)..lifted_hex.len() {
                let apart = oklab_distance(&lifted_hex[i], &lifted_hex[j]);
                assert!(
                    apart >= DISTINCT_OKLAB,
                    "{name}: focused tags {} ({}) and {} ({}) sit only {apart:.4} apart",
                    ROLES[i],
                    lifted_hex[i],
                    ROLES[j],
                    lifted_hex[j]
                );
            }
            for (j, resting_other) in resting_hex.iter().enumerate() {
                if i == j {
                    continue;
                }
                let apart = oklab_distance(&lifted_hex[i], resting_other);
                assert!(
                    apart >= DISTINCT_OKLAB,
                    "{name}: lifted {} ({}) collides with resting {} ({}) at {apart:.4}",
                    ROLES[i],
                    lifted_hex[i],
                    ROLES[j],
                    resting_other
                );
            }
        }
        saw_latte |= name == "catppuccin-latte";
        saw_tokyo |= name == "tokyo-night";
    }
    assert!(saw_latte && saw_tokyo);
}

#[test]
fn focused_hidden_device_show_button_clears_plate_and_label_contrast_across_all_stock_themes() {
    use flea::ui_logic_file_ops::card::ButtonState;

    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    assert!(palettes.len() >= 23, "stock palette coverage shrank");
    for (name, palette) in palettes {
        let theme = Theme::from_text(palette.as_str().unwrap());
        let ink = Ink::inherited(&Default::default(), theme);
        let surface = color(ink.surface).quantized();
        let row_wash = color(ink.foreground.opacity(crate::controls::ROW_FOCUS))
            .over(surface)
            .quantized();
        let focused = crate::controls::button_paint(
            ink.controls,
            ButtonState {
                focused: true,
                ..ButtonState::default()
            },
        );
        let resting = crate::controls::button_paint(ink.controls, ButtonState::default());
        assert!(
            focused.frame(0.).is_none(),
            "{name}: focused secondary Show plate must have zero border/ring"
        );
        let plate_rest = color(resting.ground).quantized();
        let plate_focus = color(focused.ground).quantized();
        let plate_hover = color(ink.controls.secondary_focus[1]).quantized();
        let plate_press = color(ink.controls.secondary_focus[2]).quantized();
        let focus_vs_row = ratio(plate_focus, row_wash);
        let label_vs_focus = ratio(color(focused.label).quantized(), plate_focus);
        let label_vs_rest = ratio(color(resting.label).quantized(), plate_rest);
        let min_row_ratio = if matches!(name.as_str(), "tokyo-night" | "catppuccin-latte") {
            1.45
        } else {
            1.25
        };
        assert!(
            focus_vs_row >= min_row_ratio,
            "{name}: focused Show plate {} on row wash {} contrast {focus_vs_row:.3} < {min_row_ratio}",
            plate_focus.hex(),
            row_wash.hex()
        );
        assert!(
            label_vs_focus >= 7.05,
            "{name}: focused Show label contrast {label_vs_focus:.3} < 7.05"
        );
        assert!(
            label_vs_rest >= 7.05,
            "{name}: resting Show label contrast {label_vs_rest:.3} < 7.05"
        );
        if matches!(name.as_str(), "tokyo-night" | "catppuccin-latte") {
            assert_ne!(plate_focus, plate_hover, "{name}: focused hover must step");
            assert_ne!(plate_hover, plate_press, "{name}: focused press must step");
        }
        // Highlighted search-result unfocused Show plate stays legible on row wash and distinct from focused plate.
        let washed = crate::controls::washed_secondary_paint(ink.controls);
        assert!(washed.frame(0.).is_none());
        let plate_washed = color(washed.ground).quantized();
        let washed_vs_row = ratio(plate_washed, row_wash);
        let label_vs_washed = ratio(color(washed.label).quantized(), plate_washed);
        assert!(
            washed_vs_row >= 1.15,
            "{name}: search-result Show plate {} on row wash {} contrast {washed_vs_row:.3} < 1.15",
            plate_washed.hex(),
            row_wash.hex()
        );
        assert!(
            label_vs_washed >= 7.05,
            "{name}: search-result Show label contrast {label_vs_washed:.3} < 7.05"
        );
        if matches!(name.as_str(), "tokyo-night" | "catppuccin-latte") {
            assert_ne!(
                plate_washed, plate_focus,
                "{name}: search-result unfocused plate must differ from focused plate"
            );
            assert!(
                ratio(plate_focus, plate_washed) >= 1.18,
                "{name}: focused vs search-result Show plate separation {:.3} < 1.18",
                ratio(plate_focus, plate_washed)
            );
        }
    }
}

#[gpui::test]
fn matched_headings_clear_both_grounds_on_search_and_reopen(cx: &mut TestAppContext) {
    for language in ["en", "ar"] {
        let view = cx.new(|cx| SettingsView::new(settings_in(language), cx));
        view.update(cx, |view, _| {
            assert_eq!(view.heading_spacing() == 0., language == "ar");
            let label = view.panel.catalog.tr("dialogs.output.layout");
            for theme in themes() {
                let ink = Ink::inherited(&Default::default(), theme);
                let surface = color(ink.surface).quantized();
                let wash = color(ink.wash14).over(surface).quantized();
                for _ in 0..2 {
                    view.panel.query_changed(label.clone());
                    let group = view
                        .panel
                        .results
                        .iter()
                        .find(|group| {
                            group.heading.is_some_and(|at| {
                                view.panel.everything_rows(group.section)[at]
                                    .label
                                    .resolve(&view.panel.catalog)
                                    == label
                            })
                        })
                        .unwrap();
                    let run = group.heading_run.unwrap();
                    let run = Some((run.start, run.length));
                    let mut title = view.heading(&label, run, false, &ink);
                    let text = color(title.style().text.color.unwrap()).quantized();
                    eprintln!(
                        "{language} {} on {} {:.3} bare {} {:.3}",
                        text.hex(),
                        wash.hex(),
                        ratio(text, wash),
                        surface.hex(),
                        ratio(text, surface)
                    );
                    assert!(ratio(text, wash) >= 4.5);
                    assert!(ratio(text, surface) >= 4.5);
                    // The lifted match stays bold and inherits the active row's text.
                    assert!(view
                        .heading(&label, run, true, &ink)
                        .style()
                        .text
                        .color
                        .is_none());
                    assert!(view
                        .heading(&label, None, false, &ink)
                        .style()
                        .text
                        .color
                        .is_none());
                    view.panel.key("escape", "", false);
                    assert!(view.panel.query.is_none());
                }
            }
        });
    }
}

fn pixel(image: &image::RgbaImage, x: u32, y: u32) -> Color {
    let [r, g, b, _] = image.get_pixel(x, y).0.map(|v| f64::from(v) / 255.);
    Color::rgb(r, g, b)
}

#[test]
fn focused_folder_memory_paints_one_selected_segment_in_both_directions() {
    let mut app = crate::test_window::headless();
    for theme in themes() {
        app.update(|cx| cx.set_global(theme));
        for language in ["en", "ar"] {
            let rtl = language == "ar";
            let window =
                crate::test_window::open_headless(&app, size(px(900.), px(730.)), |window, cx| {
                    window.set_scale_factor(1.);
                    window.set_layout_mirrored(rtl);
                    cx.new(|cx| {
                        let view = SettingsView::new(settings_in(language), cx);
                        window.focus(&view.focus, cx);
                        view
                    })
                })
                .unwrap();
            for selected in 0..4 {
                window
                    .update(&mut app, |view, _, cx| {
                        view.panel.press(view.panel.cursor, Press::Pick(selected));
                        let row = &view.panel.rows[view.panel.cursor];
                        assert_eq!(row.id, "rememberPerFolder");
                        assert_eq!(row.value, row.labels[selected]);
                        cx.notify();
                    })
                    .unwrap();
                app.run_until_parked();
                app.update_window(window.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx);
                })
                .unwrap();
                let image = crate::test_window::capture(&mut app, window.into()).unwrap();
                window
                    .update(&mut app, |view, window, _| {
                        let controls = Ink::inherited(&window.text_style(), theme).controls;
                        for stop in 0..4 {
                            let cell = view
                                .probe
                                .bounds(&format!("choice:rememberPerFolder:{stop}"))
                                .unwrap();
                            let left = if rtl {
                                px(900.) - cell.right()
                            } else {
                                cell.left()
                            };
                            let x = f32::from(left + px(3.)).ceil() as u32;
                            let right = f32::from(left + cell.size.width - px(3.)) as u32;
                            let y = f32::from(cell.center().y).round() as u32;
                            let ground = pixel(&image, x, y);
                            let expected = if stop == selected {
                                controls.segments.thumb
                            } else {
                                controls.segments.well
                            };
                            assert!(ratio(ground, color(expected)) < 1.03, "{language} {stop}");
                            let peak = (x..right)
                                .flat_map(|x| (y - 7..=y + 7).map(move |y| (x, y)))
                                .map(|(x, y)| ratio(pixel(&image, x, y), ground))
                                .fold(1., f64::max);
                            assert!(peak >= 3., "{language} {stop}: {peak:.3}");
                        }
                    })
                    .unwrap();
            }
        }
    }
}
