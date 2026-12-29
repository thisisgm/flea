use super::{
    geometry::LAYOUT_SLACK,
    panel::Panel,
    seams::{Facts, MemoryStore},
    view::SettingsView,
};
use crate::window::window_controls::tests::{draw, drive::catalog};
use gpui::{px, size, TestAppContext};

const ID: &str = "display.windowControls";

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
            let (view, cx) = cx.add_window_view(|window, cx| {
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
                view.update(cx, |view, cx| {
                    view.typeface = view.typeface.clone().at_base(text);
                    cx.notify();
                });
                cx.simulate_resize(size(px(width), px(720.)));
                draw(cx);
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
