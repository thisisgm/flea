use super::*;
use flea::keys::SHEET_GROUPS;
use flea::ui_logic_settings_pages::sheet_keyboard::group_of;

#[test]
fn unbound_commands_appear_categorized_searchable_and_bindable_in_keymap_manager() {
    let mut f = Fixture::new();
    f.click("sheet-filter-unbound");
    let listed: Vec<(String, String, Option<usize>)> =
        f.open.view.read_with(&f.open.cx, |view, _| {
            view.sheet
                .ranked
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    assert!(view.sheet.can_bind(&row.action), "{}", row.action);
                    (
                        row.action.clone(),
                        view.sheet.result_keys(i).to_owned(),
                        group_of(&row.action),
                    )
                })
                .collect()
        });
    for (action, expected_group) in [
        ("showOriginal", "move"),
        ("openTrash", "move"),
        ("addFavourite", "move"),
        ("toggleLangMarks", "look"),
        ("extThumbs", "look"),
        ("sort", "find"),
        ("sortName", "find"),
        ("sortSize", "find"),
        ("sortModified", "find"),
        ("sortCreated", "find"),
        ("sortKind", "find"),
        ("sortDefault", "find"),
        ("toggleFilterPin", "find"),
        ("newFile", "change"),
        ("clearSelection", "change"),
        ("copyRelative", "change"),
        ("copyName", "change"),
        ("copyStem", "change"),
        ("copyUri", "change"),
        ("copyQuoted", "change"),
        ("pasteLink", "change"),
        ("pasteAbsoluteLink", "change"),
        ("pasteHardLink", "change"),
        ("openWith", "change"),
        ("run", "change"),
        ("openAsText", "change"),
        ("makeExecutable", "change"),
        ("moveTo", "change"),
        ("copyTo", "change"),
        ("permissions", "change"),
        ("compare", "change"),
        ("compress", "change"),
        ("compressPassword", "change"),
        ("extract", "change"),
        ("convert", "change"),
        ("combineImages", "change"),
        ("flashDrive", "change"),
        ("tag1", "change"),
        ("clearTags", "change"),
        ("addToShelf", "change"),
        ("restoreAll", "change"),
        ("emptyTrash", "change"),
        ("updateFlea", "change"),
    ] {
        let entry = listed
            .iter()
            .find(|(id, _, _)| id == action)
            .unwrap_or_else(|| panic!("missing unbound command {action}"));
        assert!(entry.1.is_empty(), "{action} should start unbound");
        let group_idx = entry.2.unwrap_or_else(|| panic!("{action} missing group"));
        assert_eq!(SHEET_GROUPS[group_idx].id, expected_group, "{action}");
    }

    // Bind extract to ctrl-shift-e from the shortcut editor, verify custom state, then reset.
    f.click("sheet-filter-all");
    f.search("extract");
    f.open.view.read_with(&f.open.cx, |view, _| {
        assert!(view.sheet.ranked.iter().any(|row| row.action == "extract"));
    });
    f.click("sheet-set-extract");
    assert!(f.open.cx.debug_bounds("sheet-recording").is_some());
    f.press("ctrl-shift-e");
    assert_eq!(
        f.binding("e", keys::CONTROL | keys::SHIFT),
        Some(("extract".into(), true))
    );
    assert!(f.contents().contains(r#"action = "extract""#));
    f.click("sheet-filter-custom");
    f.open.view.read_with(&f.open.cx, |view, _| {
        assert_eq!(view.sheet.ranked.len(), 1);
        assert_eq!(view.sheet.ranked[0].action, "extract");
    });
    f.click("sheet-reset-extract");
    assert_eq!(f.binding("e", keys::CONTROL | keys::SHIFT), None);
    assert!(user::parse(&f.contents()).bindings.is_empty());
}
