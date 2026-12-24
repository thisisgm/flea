//! Exercise the real heading styles and the segmented control raster, including mirrored cells.
use super::{geometry_tests::settings_in, panel::Press, Ink, SettingsView};
use crate::palette::{color, Theme};
use flea::theme::{ratio, Color};
use gpui::{px, size, AppContext, HeadlessAppContext, Styled, TestAppContext};
use std::sync::Arc;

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
    let mut app = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    for theme in themes() {
        app.update(|cx| cx.set_global(theme));
        for language in ["en", "ar"] {
            let rtl = language == "ar";
            let window = app
                .open_window(size(px(900.), px(730.)), |window, cx| {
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
                    window.draw(cx).clear(cx);
                })
                .unwrap();
                let image = app.capture_screenshot(window.into()).unwrap();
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
