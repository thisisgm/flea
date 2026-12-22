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
