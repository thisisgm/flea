//! The keyboard owner is a container. Its AT-SPI focus must follow the current input.
use super::{
    sheet::{Sheet, Sources},
    tests::{english, panel},
    SettingsView, SheetView,
};
use flea::jsondoc::{self, Json};
use gpui::{TestAppContext, VisualTestContext};

pub(super) fn check_editor(cx: &mut VisualTestContext, focused: bool) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let tree = jsondoc::parse(&window.debug_a11y_tree_json().unwrap()).unwrap();
        let nodes = tree.get("nodes").and_then(Json::as_object).unwrap();
        let (id, aria) = nodes
            .iter()
            .find_map(|(id, node)| {
                let aria = node.get("aria")?;
                (aria.get("role")?.as_str()? == "TextInput").then_some((id, aria))
            })
            .expect("a mounted editor");
        assert!(aria
            .get("label")
            .and_then(Json::as_str)
            .is_some_and(|label| !label.is_empty()));
        assert_eq!(
            tree.get("active_descendant_focus").and_then(Json::as_str) == Some(id.as_str()),
            focused
        );
        assert!(aria
            .get("on_action")
            .and_then(Json::as_array)
            .unwrap()
            .iter()
            .any(|action| action.as_str() == Some("SetTextSelection")));
    });
}

#[gpui::test]
fn settings_search_keeps_focus_with_matches(cx: &mut TestAppContext) {
    let (_, mut cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_accessibility_activation();
    cx.simulate_keystrokes("/ v i e w");
    check_editor(&mut cx, true);
}

#[gpui::test]
fn shortcuts_report_the_editor_only_while_it_owns_input(cx: &mut TestAppContext) {
    let (_, mut cx) = cx.add_window_view(|window, cx| {
        let mut sheet = Sheet::new("default", english(), Sources::default());
        sheet.query_changed("view".into());
        let sheet = SheetView::new(sheet, cx);
        window.focus(&sheet.focus, cx);
        sheet
    });
    cx.simulate_accessibility_activation();
    check_editor(&mut cx, true);
    cx.simulate_keystrokes("down");
    check_editor(&mut cx, false);
    cx.simulate_keystrokes("tab");
    check_editor(&mut cx, true);
}

#[gpui::test]
fn a_queued_edit_never_reaches_a_reopened_settings_search(cx: &mut TestAppContext) {
    use crate::accessibility::text::tests::{assert_replaced, editor_id};
    let (_, mut cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_accessibility_activation();
    cx.simulate_keystrokes("/ v i e w");
    let stale = editor_id(&mut cx);
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("/ k e y");
    assert_replaced(&mut cx, stale, "key");
}
