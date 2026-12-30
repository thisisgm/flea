use super::{
    geometry::LAYOUT_SLACK,
    panel::{Panel, Side},
    seams::{Facts, MemoryStore},
    view::SettingsView,
};
use crate::window::window_controls::tests::{draw, drive::catalog};
use gpui::{px, size, TestAppContext};

const ID: &str = "display.windowControls";

#[test]
fn arabic_window_controls_label_fits_whole_in_the_narrow_row() {
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut app = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(text_system.clone())
        .build();
    for mode in ["auto", "always", "never"] {
        let settings =
            flea::jsondoc::parse(&format!(r#"{{"display":{{"windowControls":"{mode}"}}}}"#))
                .unwrap();
        let mut panel = Panel::new(
            Box::new(MemoryStore::new(settings)),
            Facts::default(),
            catalog("ar"),
        );
        panel.show_section("display");
        panel.side = Side::Pane;
        panel.cursor = panel.rows.iter().position(|row| row.id == ID).unwrap();
        let (view, mut cx) = app.add_window_view(|window, cx| {
            window.set_layout_mirrored(true);
            let mut view = SettingsView::new(panel, cx);
            view.typeface = view.typeface.at_base(20);
            view
        });
        cx.simulate_scale_factor_change(2.);
        view.update_in(&mut cx, |view, window, cx| window.focus(&view.focus, cx));
        let mut reference = None;
        for width in [560., 500.] {
            cx.simulate_resize(size(px(width), px(720.)));
            draw(&mut cx);
            for opened in [false, true] {
                if opened {
                    cx.simulate_keystrokes("enter");
                    draw(&mut cx);
                }
                let label = cx
                    .debug_bounds("settings-label-display.windowControls")
                    .unwrap();
                let complete = cx.update(|window, cx| {
                    let view = view.read(cx);
                    let row = &view.panel.rows[view.panel.cursor];
                    assert_eq!(row.selected, mode);
                    assert_eq!(view.choice_menu.opened(), opened);
                    let text = row.label.resolve(&view.panel.catalog);
                    let run = gpui::TextRun {
                        len: text.len(),
                        font: view.typeface.font.clone(),
                        ..Default::default()
                    };
                    let shaper = window.text_system();
                    let full = shaper.layout_line(&text, view.typeface.body, &[run], None);
                    assert!(
                        full.width <= label.size.width,
                        "{mode} {opened} at {width}: full label needs {:?}, has {:?}",
                        full.width,
                        label.size.width,
                    );
                    assert_eq!(view.body_lines(&text, label.size.width.into(), window), 1);
                    let scale = window.scale_factor();
                    let width = f32::from(label.size.width) * scale;
                    let origin = width - f32::from(full.width) * scale;
                    let mut ink = (f32::INFINITY, f32::NEG_INFINITY);
                    let mut clipped = 0;
                    for run in &full.runs {
                        for glyph in &run.glyphs {
                            let bounds = text_system
                                .glyph_raster_bounds(&gpui::RenderGlyphParams {
                                    font_id: run.font_id,
                                    glyph_id: glyph.id,
                                    font_size: view.typeface.body,
                                    subpixel_variant: gpui::point(0, 0),
                                    scale_factor: scale,
                                    is_emoji: glyph.is_emoji,
                                    subpixel_rendering: false,
                                    dilation: 0,
                                })
                                .unwrap();
                            if bounds.size.width.0 == 0 {
                                continue;
                            }
                            let x = (f32::from(glyph.position.x) * scale).round();
                            let left = x + bounds.left().0 as f32;
                            let right = x + bounds.right().0 as f32;
                            clipped += usize::from(origin + left < 0. || origin + right > width);
                            ink = (ink.0.min(left), ink.1.max(right));
                        }
                    }
                    assert_eq!(clipped, 0, "{mode} {opened}: glyphs outside the label box");
                    assert!(ink.0 < ink.1);
                    ink.1 - ink.0
                });
                assert_eq!(*reference.get_or_insert(complete), complete);
            }
            cx.simulate_keystrokes("escape");
        }
    }
}

#[gpui::test]
fn narrow_settings_keeps_each_window_controls_value_legible(cx: &mut TestAppContext) {
    for locale in ["en", "ar", "pseudo"] {
        for mode in ["auto", "always", "never"] {
            let settings =
                flea::jsondoc::parse(&format!(r#"{{"display":{{"windowControls":"{mode}"}}}}"#))
                    .unwrap();
            let mut panel = Panel::new(
                Box::new(MemoryStore::new(settings)),
                Facts::default(),
                catalog(locale),
            );
            panel.show_section("display");
            let row = panel.rows.iter().position(|row| row.id == ID).unwrap();
            panel.cursor = row;
            let (view, mut cx) = cx.add_window_view(|window, cx| {
                window.set_layout_mirrored(locale == "ar");
                let mut view = SettingsView::new(panel, cx);
                view.typeface = view.typeface.at_base(20);
                view
            });
            for (width, text) in [(500., 20), (560., 20), (1280., 14)] {
                // The shared pseudo fixture adds two whole words to every option.
                if width == 1280. && locale == "pseudo" {
                    continue;
                }
                view.update(&mut cx, |view, cx| {
                    view.typeface = view.typeface.clone().at_base(text);
                    cx.notify();
                });
                cx.simulate_resize(size(px(width), px(720.)));
                draw(&mut cx);
                let case = format!("{locale} {mode} at {width}");
                let label = cx
                    .debug_bounds("settings-label-display.windowControls")
                    .unwrap();
                let value = cx.debug_bounds("settings-value-display.windowControls");
                cx.update(|window, cx| {
                    let view = view.read(cx);
                    let panel = &view.panel;
                    let choice = &panel.rows[row];
                    assert_eq!(choice.selected, mode, "{case}");
                    let row_box = view.probe.bounds("row:display.windowControls").unwrap();
                    assert_eq!(row_box.size.height, px(panel.heights()[row]), "{case}");
                    let clip = view
                        .probe
                        .bounds("row:display.windowControls:mask")
                        .unwrap();
                    assert!(
                        row_box.top() >= clip.top() && row_box.bottom() <= clip.bottom(),
                        "{case}"
                    );
                    let segment = view.fits(choice, panel.pane.0, window);
                    assert_eq!(segment, width == 1280., "{case}");
                    if segment {
                        assert!(value.is_none(), "{case}: wide rows show segments");
                        assert!(
                            view.probe.bounds("step:display.windowControls").is_none(),
                            "{case}"
                        );
                        return;
                    }
                    let value = value.expect("closed row has a value box");
                    let string = choice.value.resolve(&panel.catalog);
                    let needed = view.body_lines(&string, value.size.width.into(), window);
                    let pitch = panel.scale.line(super::geometry::WRAP_LINE);
                    let room = view.room(choice, false, panel.pane.0, window);
                    if room.stacked {
                        assert!(
                            value.size.height >= px(needed as f32 * pitch) - px(1.),
                            "{case}: value needs {needed} lines in {value:?}"
                        );
                    } else {
                        assert!(
                            view.shaped(string, view.typeface.body, window)
                                <= f32::from(value.size.width) + LAYOUT_SLACK,
                            "{case}: single-line value clipped"
                        );
                    }
                    assert!(
                        label.top() >= row_box.top() && label.bottom() <= row_box.bottom(),
                        "{case}: label outside its row"
                    );
                    // At 500 px the label may elide to leave the entire value visible.
                    if width > 500. {
                        let label_text = choice.label.resolve(&panel.catalog);
                        let label_lines = view.label_lines(choice, None, panel.pane.0, window);
                        assert!(
                            view.shaped(label_text.clone(), view.typeface.body, window)
                                <= f32::from(label.size.width)
                                || view.body_lines(&label_text, label.size.width.into(), window)
                                    == label_lines
                                    && label_lines > 1,
                            "{case}: label clipped"
                        );
                    }
                    let chevron = view.probe.bounds("step:display.windowControls").unwrap();
                    if room.stacked {
                        assert!(label.bottom() <= value.top(), "{case}: value below label");
                        assert_eq!(label.left(), value.left(), "{case}: same leading spine");
                    }
                    assert_eq!(
                        chevron.center().y,
                        row_box.center().y,
                        "{case}: chevron stays centered"
                    );
                });
            }
        }
    }
}
