use super::*;

#[test]
fn inert_about_update_rows_stay_quiet_on_section_pages() {
    let mut row = Row::action(
        "updateFlea",
        "settings.about.update_flea",
        "download",
        flea::ui_logic_settings_pages::Text::data("Checking"),
    );
    assert!(row_hoverable(&Line::row(&row, 0, false)));
    row.inert = true;
    assert!(!row_hoverable(&Line::row(&row, 0, false)));
    assert!(row_hoverable(&Line::result(&row, None, Some(0), false)));
}

#[cfg(test)]
#[gpui::test]
fn stale_row_and_search_hit_generations_are_rejected(cx: &mut gpui::TestAppContext) {
    let view = cx.update(|cx| {
        use gpui::AppContext as _;
        cx.new(|cx| SettingsView::new(crate::g2::settings_pages::tests::panel("{}"), cx))
    });
    view.update(cx, |view, _| {
        let row_gen = view.panel.generation;
        let row_at = view.panel.cursor;
        assert!(view.shown_row(row_gen, row_at, None).is_some());
        view.panel.show_section("display");
        assert!(view.shown_row(row_gen, row_at, None).is_none());

        view.panel.query_changed("trash".to_owned());
        let search_gen = view.panel.generation;
        assert!(view.shown_row(search_gen, 0, Some(0)).is_some());
        assert!(view.shown_row(search_gen, 0, None).is_none());
        view.panel.query_changed("density".to_owned());
        let next_gen = view.panel.generation;
        assert!(view.shown_row(next_gen, 0, Some(0)).is_some());
        assert!(view.shown_row(search_gen, 0, Some(0)).is_none());
        view.panel.search_key("escape", "");
        assert!(view.shown_row(next_gen, 0, Some(0)).is_none());
        let after_esc = view.panel.generation;
        assert_ne!(after_esc, next_gen);
        assert!(view.shown_row(after_esc, row_at, None).is_some());

        view.panel.key("/", "/", false);
        let slash_gen = view.panel.generation;
        assert_ne!(slash_gen, after_esc);
        assert!(view.shown_row(after_esc, row_at, None).is_none());

        view.panel.search_key("backspace", "");
        let after_bs = view.panel.generation;
        assert_ne!(after_bs, slash_gen);
        assert!(!view.panel.searching());
        assert!(view.shown_row(slash_gen, row_at, None).is_none());
        assert!(view.shown_row(after_bs, row_at, None).is_some());

        view.panel.key("/", "/", false);
        let slash_two = view.panel.generation;
        view.panel.search_key("escape", "");
        assert!(!view.panel.searching());
        assert!(view.shown_row(slash_two, row_at, None).is_none());
    });
}

#[gpui::test]
fn focused_unsegmented_choice_row_claims_single_active_descendant_with_value(
    app: &mut gpui::TestAppContext,
) {
    use flea::jsondoc::{self, Json};
    use gpui::{px, size};

    app.update(|cx| cx.set_global(crate::palette::Theme::default()));
    let (view, cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        let mut panel = crate::g2::settings_pages::geometry_tests::settings_in("en");
        panel.show_section("preview");
        let target = panel
            .rows
            .iter()
            .position(|row| row.id == "preview.thumbSize")
            .expect("unsegmented choice row");
        panel.cursor = target;
        panel.side = Side::Pane;
        let view = SettingsView::new(panel, cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.simulate_accessibility_activation();
    let expected = view.read_with(cx, |view, _| {
        assert!(view.panel.query.is_none());
        let row = &view.panel.rows[view.panel.cursor];
        assert_eq!(row.id, "preview.thumbSize");
        format!(
            "{} ({})",
            row.label.resolve(&view.panel.catalog),
            row.value.resolve(&view.panel.catalog)
        )
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let tree = jsondoc::parse(&window.debug_a11y_tree_json().expect("a11y tree")).unwrap();
        let nodes = tree.get("nodes").and_then(Json::as_object).unwrap();
        let active_id = tree
            .get("active_descendant_focus")
            .and_then(Json::as_str)
            .expect("single active descendant");
        let active = nodes
            .iter()
            .find_map(|(id, node)| (id == active_id).then_some(node))
            .expect("active descendant node");
        let aria = active.get("aria").unwrap();
        assert_eq!(aria.get("role").and_then(Json::as_str), Some("Button"));
        assert_eq!(
            aria.get("label").and_then(Json::as_str),
            Some(expected.as_str())
        );
        let matching = nodes
            .iter()
            .filter(|(_, node)| {
                node.get("aria")
                    .and_then(|aria| aria.get("label"))
                    .and_then(Json::as_str)
                    == Some(expected.as_str())
            })
            .count();
        assert_eq!(matching, 1, "unsegmented choice must emit one Button node");
    });
}
