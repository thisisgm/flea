// View and Preview control states and their saved defaults.
use super::*;
use crate::jsondoc::{parse, Json};
use crate::ui_logic_settings_pages::rows::Kind;
use crate::ui_logic_settings_pages::test_support::say;

fn view(text: &str) -> Vec<Row> {
    view_rows(&State::new(&parse(text).expect("fixture parses")))
}

#[test]
fn preview_rows_follow_each_view_independently() {
    let keys = ["preview.column", "preview.list", "preview.grid"];
    let defaults = parse("{}").unwrap();
    let rows = preview_rows(&State::new(&defaults));
    assert_eq!(
        rows[1..4]
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        keys
    );
    assert_eq!([rows[1].on, rows[2].on, rows[3].on], [true, false, false]);
    assert_eq!(say(&rows[3].label), "Show the preview pane in Grid view");

    for (view, bits) in [
        ("list", [false, true, false]),
        ("grid", [false, false, true]),
    ] {
        let data = parse(&format!(
            r#"{{"preview":{{"column":false,"{view}":true}}}}"#
        ))
        .unwrap();
        let rows = preview_rows(&State::new(&data));
        assert_eq!([rows[1].on, rows[2].on, rows[3].on], bits);
        assert!(row(&rows, "preview.loadOn").available);
    }
    for key in keys {
        assert!(crate::ui_logic_settings_pages::uistate::WINDOW_LEAF_KEYS.contains(&key));
    }
}

fn row<'a>(rows: &'a [Row], id: &str) -> &'a Row {
    rows.iter()
        .find(|row| row.id == id)
        .unwrap_or_else(|| panic!("no row {id}"))
}

#[test]
fn layout_and_navigation_keep_their_control_count() {
    let rows = view("{}");
    assert_eq!(
        rows.iter()
            .filter(|row| matches!(row.kind, Kind::Check | Kind::Choice))
            .count(),
        25
    );
    assert!(!row(&rows, "scrollKeepsCursor").on);
    assert!(row(&view(r#"{"scrollKeepsCursor":true}"#), "scrollKeepsCursor").on);
}

#[test]
fn folder_size_follows_columns_and_ships_total_size() {
    let rows = view("{}");
    let at = |id: &str| rows.iter().position(|row| row.id == id).unwrap();
    assert_eq!(at("folderSize"), at("columns") + 1);
    let size = row(&rows, "folderSize");
    assert_eq!(
        (size.kind, say(&size.label).as_str()),
        (Kind::Choice, "Folder size")
    );
    assert_eq!(size.values, ["size", "items"]);
    let labels: Vec<_> = size.labels.iter().map(say).collect();
    assert_eq!(labels, ["Total size", "Item count"]);
    for (held, drawn) in [
        ("{}", "size"),
        (r#"{"folderSize":"items"}"#, "items"),
        (r#"{"folderSize":"size"}"#, "size"),
        (r#"{"folderSize":"hidden"}"#, "size"),
    ] {
        assert_eq!(row(&view(held), "folderSize").selected, drawn, "{held}");
    }
}

#[test]
fn drag_files_sits_before_open_folders_while_dragging_and_ships_normal() {
    let rows = view("{}");
    let at = |id: &str| rows.iter().position(|row| row.id == id).unwrap();
    assert_eq!(at("fileDragMode") + 1, at("openFoldersWhileDragging"));
    let drag = row(&rows, "fileDragMode");
    assert_eq!(
        (drag.kind, say(&drag.label).as_str()),
        (Kind::Choice, "Drag files")
    );
    assert_eq!(drag.values, ["normal", "modifier", "disabled"]);
    let labels: Vec<_> = drag.labels.iter().map(say).collect();
    assert_eq!(labels, ["Normal", "Hold Ctrl or Shift", "Disabled"]);
    for (held, drawn) in [
        ("{}", "normal"),
        (r#"{"fileDragMode":"modifier"}"#, "modifier"),
        (r#"{"fileDragMode":"disabled"}"#, "disabled"),
        (r#"{"fileDragMode":"sometimes"}"#, "normal"),
    ] {
        assert_eq!(row(&view(held), "fileDragMode").selected, drawn, "{held}");
    }
}

#[test]
fn open_folders_in_place_follows_open_folders_while_dragging_and_ships_on() {
    let rows = view("{}");
    let at = |id: &str| rows.iter().position(|row| row.id == id).unwrap();
    assert_eq!(at("outline"), at("openFoldersWhileDragging") + 1);
    assert!(row(&rows, "outline").on);
    assert!(row(&view(r#"{"outline":true}"#), "outline").on);
    assert!(!row(&view(r#"{"outline":false}"#), "outline").on);
}

#[test]
fn extract_archives_when_opened_follows_open_folders_in_place_and_ships_on() {
    let rows = view("{}");
    let at = |id: &str| rows.iter().position(|row| row.id == id).unwrap();
    assert_eq!(at("extractOnOpen"), at("outline") + 1);
    assert!(row(&rows, "extractOnOpen").on);
    assert!(row(&view(r#"{"extractOnOpen":true}"#), "extractOnOpen").on);
    assert!(!row(&view(r#"{"extractOnOpen":false}"#), "extractOnOpen").on);
}

#[test]
fn the_empty_folder_checkboxes_ship_off_and_follow_their_own_keys() {
    for (data, on) in [
        ("{}", [false, false]),
        (r#"{"emptyFolderRotate":true}"#, [false, true]),
        (r#"{"emptyFolderOmi":true}"#, [true, false]),
        (
            r#"{"emptyFolderOmi":true,"emptyFolderRotate":true}"#,
            [true, true],
        ),
        (
            r#"{"emptyFolderOmi":false,"emptyFolderRotate":false}"#,
            [false, false],
        ),
    ] {
        let rows = view(data);
        for ((id, label), on) in [
            ("emptyFolderOmi", "Show Omi in empty folders"),
            ("emptyFolderRotate", "Rotate empty folder messages"),
        ]
        .into_iter()
        .zip(on)
        {
            let row = row(&rows, id);
            assert_eq!(row.kind, Kind::Check);
            assert_eq!(row.on, on, "{id} in {data}");
            assert_eq!(say(&row.label), label);
        }
    }
}

#[test]
fn the_schema_ships_the_rows_as_041_draws_and_takes_only_booleans() {
    let fresh = crate::uistate::from_file("{}");
    for (key, on) in [
        ("highlightHover", false),
        ("tabsAsIcons", false),
        ("emptyFolderOmi", false),
        ("emptyFolderRotate", false),
    ] {
        assert_eq!(
            fresh.get(key).and_then(Json::as_bool),
            Some(on),
            "{key} ships {on}"
        );
        let good = parse(&format!(r#"{{"{key}":{}}}"#, !on)).unwrap();
        assert!(
            crate::uistate::patched(&fresh, &good).is_ok(),
            "{key} takes a boolean"
        );
        let bad = parse(&format!(r#"{{"{key}":"yes"}}"#)).unwrap();
        let message = crate::uistate::patched(&fresh, &bad).expect_err("a word is refused");
        assert!(message.contains(key), "{message} names {key}");
    }
}

#[test]
fn issue_434_row_wrap_survives_state_round_trip_and_requires_a_boolean() {
    let fresh = crate::uistate::from_file("{}");
    assert_eq!(
        fresh.get("gridWrapRows").and_then(Json::as_bool),
        Some(false)
    );
    let patch = parse(r#"{"gridWrapRows":true}"#).unwrap();
    let updated = crate::uistate::patched(&fresh, &patch).unwrap();
    let loaded = crate::uistate::from_file(&crate::jsondoc::render(&updated));
    assert_eq!(
        say(&row(&view_rows(&State::new(&loaded)), "wrapCursor").value),
        "Grid rows"
    );
    assert_eq!(
        loaded.get("wrapAtEnds").and_then(Json::as_bool),
        Some(false)
    );
    for invalid in [r#"{"gridWrapRows":"true"}"#, r#"{"gridWrapRows":1}"#] {
        let message = crate::uistate::patched(&fresh, &parse(invalid).unwrap()).unwrap_err();
        assert!(message.contains("gridWrapRows"));
    }
}

#[test]
fn quick_look_expanded_sits_in_its_group_and_ships_off() {
    let fresh = preview_rows(&State::new(&parse("{}").unwrap()));
    let at = |id: &str| fresh.iter().position(|row| row.id == id).unwrap();
    let idx = at("preview.quickLookExpanded");
    assert_eq!(fresh[idx - 1].kind, Kind::Group);
    assert_eq!(say(&fresh[idx - 1].label), "Quick Look");
    assert_eq!(
        (
            fresh[idx].kind,
            say(&fresh[idx].label).as_str(),
            fresh[idx].on
        ),
        (Kind::Check, "Open expanded", false)
    );
    let on = preview_rows(&State::new(
        &parse(r#"{"preview":{"quickLookExpanded":true}}"#).unwrap(),
    ));
    assert!(row(&on, "preview.quickLookExpanded").on);
}

#[test]
fn quick_look_name_bar_ships_off_and_toggles_cleanly() {
    use crate::ui_logic_settings_pages::edit::{activate, Edit};

    let defaults = parse("{}").unwrap();
    let rows = preview_rows(&State::new(&defaults));
    let at = rows
        .iter()
        .position(|row| row.id == "preview.nameBar")
        .expect("preview.nameBar row");
    assert_eq!(rows[at - 2].kind, Kind::Group);
    assert_eq!(say(&rows[at - 2].label), "Quick Look");
    assert_eq!(rows[at - 1].id, "preview.quickLookExpanded");
    let check = &rows[at];
    assert_eq!(check.kind, Kind::Check);
    assert_eq!(
        say(&check.label),
        "Show file name over pictures, video, and audio"
    );
    assert!(!check.on);
    assert_eq!(
        activate("preview", check, &defaults, 14),
        Edit::Patch(parse(r#"{"preview":{"nameBar":true}}"#).unwrap())
    );
    let enabled = parse(r#"{"preview":{"nameBar":true}}"#).unwrap();
    let on_row = row(&preview_rows(&State::new(&enabled)), "preview.nameBar").clone();
    assert!(on_row.on);
    assert_eq!(
        activate("preview", &on_row, &enabled, 14),
        Edit::Patch(parse(r#"{"preview":{"nameBar":false}}"#).unwrap())
    );
}
