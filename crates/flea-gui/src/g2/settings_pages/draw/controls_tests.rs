use super::*;
use crate::g2::settings_pages::geometry_tests::settings_in;
use gpui::{
    accesskit::{Action, Node},
    Element, TestAppContext,
};

#[gpui::test]
fn settings_choice_accessibility_follows_localized_value_and_search(cx: &mut TestAppContext) {
    let settings = cx.new(|cx| SettingsView::new(settings_in("de"), cx));
    settings.update(cx, |view, cx| {
        let ink = Ink::default();
        let index = view.panel.cursor;
        for selected in [1, 2] {
            if selected == 2 {
                view.panel.press(index, Press::Pick(2));
            }
            let row = &view.panel.rows[index];
            assert_eq!(row.id, "rememberPerFolder");
            let line = Line::row(row, index, true);
            let rows = Rows {
                view,
                ink: &ink,
                heights: &[],
            };
            for (stop, option) in row.labels.iter().enumerate() {
                let label = option.resolve(&view.panel.catalog);
                let cell = rows.control_target(
                    div().id(("settings-cell", stop)),
                    &line,
                    Press::Pick(stop),
                    label.clone(),
                    Some(*option == row.value),
                    cx,
                );
                let mut node = Node::new(cell.a11y_role().unwrap());
                cell.write_a11y_info(&mut node);
                assert_eq!(node.role(), gpui::Role::Button);
                assert_eq!(node.label(), Some(label.as_str()));
                assert_eq!(node.is_selected(), Some(selected == stop));
                assert!(node.supports_action(Action::Click));
            }
        }
        view.panel.query_changed("a".into());
        let clear = view.search_clear(cx);
        let mut node = Node::new(clear.a11y_role().unwrap());
        clear.write_a11y_info(&mut node);
        assert_eq!(node.role(), gpui::Role::Button);
        assert!(node
            .label()
            .is_some_and(|name| !name.is_empty() && name != "Remove Filter"));
        assert!(node.supports_action(Action::Click));
        view.panel.query_changed(String::new());
        assert!(view.search_clear(cx).a11y_role().is_none());
    });
}
