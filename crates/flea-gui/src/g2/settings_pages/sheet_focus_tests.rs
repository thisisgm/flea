use super::{seams::Ink, sheet::Sheet, SheetView};
use crate::g2::settings_pages::{sheet::Sources, tests::english};
use gpui::{px, size, TestAppContext};

#[gpui::test]
fn keymap_search_and_results_share_one_strong_edge(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut sheet = Sheet::new("default", english(), Sources::default());
        sheet.query_changed("view".into());
        SheetView::new(sheet, cx)
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&view.read(cx).focus.clone(), cx);
    });
    for (keys, in_results) in [("", false), ("down", true), ("tab", false)] {
        if !keys.is_empty() {
            cx.simulate_keystrokes(keys);
        }
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let ink = Ink::inherited(&window.text_style(), crate::palette::Theme::default());
            assert_eq!(view.read(cx).results_focus.is_focused(window), in_results);
            let quads = window.painted_quads();
            let count = |color| {
                quads
                    .iter()
                    .filter(|quad| {
                        quad.background.as_solid() == Some(color)
                            && quad.bounds.size.width == px(2.).scale(window.scale_factor())
                    })
                    .count()
            };
            assert_eq!(count(ink.controls.focus), 1);
            assert_eq!(count(ink.controls.rail_quiet), usize::from(!in_results));
        });
    }
}
