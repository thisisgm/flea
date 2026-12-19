use super::{opened, query};
use crate::g2::settings_pages::{scroll_tests::draw, SheetView};
use gpui::{px, size, Entity, Modifiers, TestAppContext, VisualTestContext};

fn assert_search_caret(view: &Entity<SheetView>, cx: &mut VisualTestContext) {
    draw(cx);
    cx.update(|window, cx| {
        let view = view.read(cx);
        assert!(view.sheet.ranked.is_empty());
        assert!(view.focus.is_focused(window));
        let scale = window.scale_factor();
        let card = view.probe.bounds("card").expect("card drawn").scale(scale);
        let body = view.probe.bounds("body").expect("body drawn").scale(scale);
        assert!(
            window.painted_quads().iter().any(|quad| {
                quad.bounds.size == size(px(1.), px(16.)).scale(scale)
                    && card.contains(&quad.bounds.center())
                    && quad.bounds.bottom() <= body.top()
            }),
            "the search caret is painted above the results"
        );
    });
}

#[gpui::test]
fn keymap_sheet_recovers_search_focus_when_the_last_result_disappears(cx: &mut TestAppContext) {
    let (shell, cx, _) = opened(cx);
    let view = shell.read_with(cx, |shell, _| {
        shell.settings.sheet.clone().expect("sheet opened")
    });
    let path = "/r9uniquematch.txt";
    view.update_in(cx, |view, window, cx| {
        let mut sources = view.sheet.sources.clone();
        sources.recent.push(path.into());
        view.set_sources(sources, window, cx);
    });
    query(&shell, cx, "r9uniquematch");
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.update(|window, cx| {
        let view = view.read(cx);
        assert_eq!(view.sheet.ranked.len(), 1);
        assert_eq!(view.sheet.ranked[0].path, path);
        assert!(view.results_focus.is_focused(window));
    });

    view.update_in(cx, |view, window, cx| {
        let mut sources = view.sheet.sources.clone();
        sources.recent.retain(|recent| recent != path);
        view.set_sources(sources, window, cx);
    });
    assert_search_caret(&view, cx);
    cx.simulate_keystrokes("x");
    view.read_with(cx, |view, _| assert_eq!(view.sheet.query, "r9uniquematchx"));

    draw(cx);
    let empty = view.read_with(cx, |view, _| view.probe.bounds("body").expect("body drawn"));
    cx.simulate_click(empty.center(), Modifiers::none());
    assert_search_caret(&view, cx);
    cx.simulate_keystrokes("y");
    view.read_with(cx, |view, _| {
        assert_eq!(view.sheet.query, "r9uniquematchxy")
    });
}
