//! Settings rows and search results under a resting pointer follow Highlight on hover: off, nothing lifts; on, the row takes the cursor.
use super::scroll_tests::{draw, lone, result_lines};
use super::tests::panel;
use super::view::SettingsView;
use crate::list::hover_wash::HoverWash;
use flea::ui_logic_settings_pages::rows::focusable;
use gpui::{Modifiers, TestAppContext};

#[gpui::test]
fn highlight_hover_governs_the_settings_row_lift(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| SettingsView::new(panel("{}"), cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
    let (cursor, side, index, id) = view.read_with(cx, |view, _| {
        let panel = &view.panel;
        let (index, row) = panel
            .rows
            .iter()
            .enumerate()
            .filter(|(index, row)| *index != panel.cursor && focusable(row))
            .nth(1)
            .expect("a second focusable row away from the cursor");
        (panel.cursor, panel.side, index, row.id.clone())
    });
    let row = view
        .read_with(cx, |view, _| view.probe.bounds(&format!("row:{id}")))
        .expect("the row is drawn");
    for (on, x) in [(false, 0.25), (true, 0.5)] {
        cx.update(|_, cx| cx.set_global(HoverWash(on)));
        cx.simulate_mouse_move(
            gpui::point(row.origin.x + row.size.width * x, row.center().y),
            None,
            Modifiers::none(),
        );
        cx.run_until_parked();
        let now = view.read_with(cx, |view, _| (view.panel.cursor, view.panel.side));
        if on {
            assert_eq!(now.0, index, "on, the row {id} under the pointer lifts");
        } else {
            assert_eq!(now, (cursor, side), "off, a resting pointer lifts no row");
        }
    }
}

#[gpui::test]
fn highlight_hover_governs_the_settings_search_hit(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| SettingsView::new(panel("{}"), cx));
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
    let focus = view.read_with(cx, |view, _| view.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("/ s");
    draw(cx);
    let hit = view.read_with(cx, |view, _| view.panel.hit);
    let lines = result_lines(&view, cx);
    let (id, target) = (0..lines.len())
        .filter(|&at| lone(&lines, at))
        .filter_map(|at| lines[at].1.map(|line| (lines[at].0.clone(), line)))
        .find(|&(_, line)| line > hit)
        .expect("a second result away from the highlight");
    let row = view
        .read_with(cx, |view, _| view.probe.bounds(&format!("row:{id}")))
        .expect("the result is drawn");
    for (on, x) in [(false, 0.25), (true, 0.5)] {
        cx.update(|_, cx| cx.set_global(HoverWash(on)));
        cx.simulate_mouse_move(
            gpui::point(row.origin.x + row.size.width * x, row.center().y),
            None,
            Modifiers::none(),
        );
        draw(cx);
        let now = view.read_with(cx, |view, _| view.panel.hit);
        if on {
            assert_eq!(
                now, target,
                "on, the result {id} under the pointer takes the hit"
            );
        } else {
            assert_eq!(now, hit, "off, a resting pointer leaves the search hit");
        }
    }
}
