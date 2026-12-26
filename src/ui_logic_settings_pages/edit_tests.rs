// The writers ui/SettingsPanel.qml calls through ui/ViewState.qml, each as the patch it sends.
use super::super::pages::{self, State};
use super::super::Text;
use super::*;
use crate::jsondoc::{parse, render};
use crate::ui_logic_settings_pages::test_support::say;

fn rows(section: &str, text: &str) -> (Json, Vec<Row>) {
    let data = parse(text).expect("fixture parses");
    let rows = pages::rows(section, &State::new(&data), Vec::new(), Vec::new);
    (data, rows)
}

fn find<'a>(rows: &'a [Row], id: &str) -> &'a Row {
    rows.iter()
        .find(|row| row.id == id)
        .unwrap_or_else(|| panic!("no row {id}"))
}

fn patch(edit: Edit) -> String {
    match edit {
        Edit::Patch(json) => render(&json).replace(['\n', ' '], ""),
        other => panic!("not a patch: {other:?}"),
    }
}

#[test]
fn a_check_writes_its_dotted_leaf() {
    let (data, view) = rows("view", "{}");
    assert_eq!(
        patch(activate("view", find(&view, "foldersFirst"), &data, 14)),
        r#"{"foldersFirst":false}"#
    );
    assert_eq!(
        patch(activate("view", find(&view, "showGitStatus"), &data, 14)),
        r#"{"showGitStatus":true}"#
    );
    let (data, places) = rows("places", "{}");
    assert_eq!(
        patch(pick(find(&places, "places.sidebar"), &data, 14, 1)),
        r#"{"places":{"rail":"shown","autoHide":true}}"#
    );
    assert_eq!(
        patch(pick(find(&places, "places.sizesAndCounts"), &data, 14, 2)),
        r#"{"places":{"driveSize":false,"trashCount":true}}"#
    );
}

#[test]
fn animations_writes_display_animations_and_a_greyed_row_writes_nothing() {
    let (data, display) = rows("display", "{}");
    assert_eq!(
        patch(activate(
            "display",
            find(&display, "display.animations"),
            &data,
            14
        )),
        r#"{"display":{"animations":false}}"#
    );
    let (data, display) = rows("display", r#"{"display":{"animations":false}}"#);
    assert_eq!(
        patch(activate(
            "display",
            find(&display, "display.animations"),
            &data,
            14
        )),
        r#"{"display":{"animations":true}}"#
    );
    let still = State {
        hypr_animations: false,
        ..State::new(&data)
    };
    let display = pages::rows("display", &still, Vec::new(), Vec::new);
    assert_eq!(
        activate("display", find(&display, "display.animations"), &data, 14),
        Edit::None
    );
}

#[test]
fn a_hint_and_stepping_a_switch_do_nothing() {
    let (data, view) = rows("view", "{}");
    let hint = view.iter().find(|row| row.kind == Kind::Hint).unwrap();
    assert_eq!(activate("view", hint, &data, 14), Edit::None);
    assert_eq!(step(find(&view, "foldersFirst"), &data, 14, 1), Edit::None);
}

#[test]
fn a_choice_walks_with_wrap_and_numbers_stay_numbers() {
    let (data, view) = rows("view", r#"{"density":"comfortable"}"#);
    assert_eq!(
        patch(activate("view", find(&view, "density"), &data, 14)),
        r#"{"density":"tight"}"#
    );
    assert_eq!(
        patch(step(find(&view, "density"), &data, 14, -1)),
        r#"{"density":"normal"}"#
    );
    assert_eq!(
        patch(step(find(&view, "columnsLimit"), &data, 14, 1)),
        r#"{"columnsLimit":4}"#
    );
    assert_eq!(
        patch(step(find(&view, "sort.key"), &data, 14, -1)),
        r#"{"sort":{"key":"kind"}}"#
    );
    let (data, places) = rows("places", "{}");
    assert_eq!(
        patch(step(find(&places, "places.sidebarWidth"), &data, 14, 1)),
        r#"{"places":{"sidebarWidth":224}}"#
    );
}

#[test]
fn an_unknown_stored_value_walks_from_before_the_first() {
    let (data, view) = rows("view", r#"{"density":"huge"}"#);
    assert_eq!(
        patch(step(find(&view, "density"), &data, 14, 1)),
        r#"{"density":"tight"}"#
    );
    assert_eq!(
        patch(step(find(&view, "density"), &data, 14, -1)),
        r#"{"density":"comfortable"}"#
    );
}

#[test]
fn the_preset_walks_the_five_presets() {
    let (data, keys) = rows("keys", r#"{"keys":"windows"}"#);
    assert_eq!(
        patch(step(find(&keys, "preset"), &data, 14, 1)),
        r#"{"keys":"commander"}"#
    );
    assert_eq!(
        patch(step(find(&keys, "preset"), &data, 14, -1)),
        r#"{"keys":"mac"}"#
    );
    let (data, keys) = rows("keys", r#"{"keys":"commander"}"#);
    assert_eq!(
        patch(step(find(&keys, "preset"), &data, 14, 1)),
        r#"{"keys":"default"}"#
    );
    assert_eq!(
        patch(step(find(&keys, "preset"), &data, 14, -1)),
        r#"{"keys":"windows"}"#
    );
}

#[test]
fn text_mode_pins_and_follows_and_the_ruler_steps() {
    let (data, display) = rows("display", "{}");
    assert_eq!(
        patch(activate("display", find(&display, "textMode"), &data, 14)),
        r#"{"display":{"textSize":{"mode":14}}}"#
    );
    let (data, display) = rows("display", r#"{"display":{"textSize":{"mode":14}}}"#);
    assert_eq!(
        patch(activate("display", find(&display, "textMode"), &data, 14)),
        r#"{"display":{"textSize":{"mode":"system"}}}"#
    );
    assert_eq!(
        patch(step(find(&display, "textStop"), &data, 14, 1)),
        r#"{"display":{"textSize":{"mode":16}}}"#
    );
    assert_eq!(
        patch(step(find(&display, "textStop"), &data, 14, -1)),
        r#"{"display":{"textSize":{"mode":12}}}"#
    );
}

#[test]
fn pages_and_host_rows_leave_the_patch_to_others() {
    let (data, view) = rows("view", "{}");
    assert_eq!(
        activate("view", find(&view, "columns"), &data, 14),
        Edit::Open("columns")
    );
    assert_eq!(
        activate("view", find(&view, "startFolder"), &data, 14),
        Edit::Host("startFolder".into())
    );
    let (data, columns) = rows("columns", "{}");
    assert!(columns.iter().all(|row| row.id != "backView"));
    assert_eq!(
        patch(activate(
            "columns",
            find(&columns, "column:size"),
            &data,
            14
        )),
        r#"{"columns":["name","date"]}"#
    );
    assert_eq!(
        patch(activate(
            "columns",
            find(&columns, "column:kind"),
            &data,
            14
        )),
        r#"{"columns":["name","size","date","kind"]}"#
    );
    let (data, places) = rows("places", "{}");
    assert_eq!(
        activate("places", &places[0], &data, 14),
        Edit::Host("addFavourite".into())
    );
}

#[test]
fn language_controls_navigate_or_request_a_host_write() {
    let data = Json::Null;
    let open = Row::action(
        "openLanguage",
        "settings.about.language",
        "globe",
        Text::Empty,
    );
    assert_eq!(activate("about", &open, &data, 14), Edit::Open("language"));

    let german = Row::check("language:de", "settings.about.language", "", false);
    assert_eq!(
        activate("language", &german, &data, 14),
        Edit::Host("language:de".into())
    );
    let english = Row::check("language:en", "settings.about.language", "", true);
    assert_eq!(activate("language", &english, &data, 14), Edit::None);
}

#[test]
fn grouped_menu_writes_preserve_unrelated_ids_and_toggle_actions() {
    let (data, menus) = rows(
        "menus",
        r#"{"menu":{"hidden":["delete","shelf","actions","runScript","rclone","vendor-item"]}}"#,
    );
    assert_eq!(
        patch(activate("menus", find(&menus, "actions"), &data, 14)),
        r#"{"menu":{"hidden":["delete","shelf","runScript","rclone","vendor-item"]}}"#
    );
    assert_eq!(
        patch(activate("menus", find(&menus, "moveto"), &data, 14)),
        r#"{"menu":{"hidden":["delete","shelf","actions","runScript","rclone","vendor-item","moveto","copyto"]}}"#
    );
    assert_eq!(
        patch(activate("menus", find(&menus, "keyHints"), &data, 14)),
        r#"{"keyHints":true}"#
    );
    let (data, menus) = rows("menus", r#"{"menu":{"hidden":[]}}"#);
    assert_eq!(
        patch(activate("menus", find(&menus, "actions"), &data, 14)),
        r#"{"menu":{"hidden":["actions"]}}"#
    );
}

#[test]
fn wrap_cursor_writes_both_leaves_for_pointer_and_keyboard() {
    let (data, view) = rows("view", r#"{"wrapAtEnds":true,"gridWrapRows":false}"#);
    let row = find(&view, "wrapCursor");
    assert_eq!(say(&row.value), "Wrap at list ends");
    assert_eq!(
        patch(activate("view", row, &data, 14)),
        r#"{"wrapAtEnds":false,"gridWrapRows":true}"#
    );
    assert_eq!(
        patch(pick(row, &data, 14, 1)),
        r#"{"wrapAtEnds":true,"gridWrapRows":false}"#
    );
    assert_eq!(
        patch(pick(row, &data, 14, 3)),
        r#"{"wrapAtEnds":true,"gridWrapRows":true}"#
    );
}

#[test]
fn a_pointer_pick_writes_the_cell_or_the_stop_it_names() {
    let (data, view) = rows("view", "{}");
    assert_eq!(
        patch(pick(find(&view, "density"), &data, 14, 3)),
        r#"{"density":"comfortable"}"#
    );
    assert_eq!(
        patch(pick(find(&view, "columnsLimit"), &data, 14, 0)),
        r#"{"columnsLimit":2}"#
    );
    assert_eq!(
        pick(find(&view, "density"), &data, 14, 9),
        Edit::None,
        "a cell past the last does nothing"
    );
    let (data, keys) = rows("keys", "{}");
    assert_eq!(
        patch(pick(find(&keys, "preset"), &data, 14, 1)),
        r#"{"keys":"vim"}"#
    );
    let (data, display) = rows("display", "{}");
    assert_eq!(
        patch(pick(find(&display, "textMode"), &data, 14, 1)),
        r#"{"display":{"textSize":{"mode":14}}}"#
    );
    assert_eq!(
        pick(find(&display, "textStop"), &data, 14, 0),
        Edit::None,
        "the ruler only reports while Omarchy owns the size"
    );
    let (data, display) = rows("display", r#"{"display":{"textSize":{"mode":14}}}"#);
    assert_eq!(
        patch(pick(find(&display, "textStop"), &data, 14, 6)),
        r#"{"display":{"textSize":{"mode":20}}}"#
    );
}

#[test]
fn a_moved_column_writes_the_whole_order_and_stops_at_either_end() {
    let (data, columns) = rows("columns", r#"{"columns":["name","size","date"]}"#);
    let moved = |id: &str, by: isize| move_column(find(&columns, id), &data, by);
    for (id, by, order) in [
        ("column:mode", 2, "size,date,mode,created,kind"),
        ("column:kind", -1, "mode,size,date,kind,created"),
        ("column:date", -9, "date,mode,size,created,kind"),
        ("column:size", 9, "mode,date,created,kind,size"),
    ] {
        let order = order.replace(',', r#"",""#);
        assert_eq!(
            patch(moved(id, by)),
            format!(r#"{{"columnOrder":["{order}"]}}"#)
        );
    }
    for (id, by) in [("column:mode", -1), ("column:kind", 1), ("column:date", 0)] {
        assert_eq!(moved(id, by), Edit::None, "{id} by {by}");
    }
    assert_eq!(
        move_column(&columns[1], &data, 1),
        Edit::None,
        "the name stays first"
    );
}

#[test]
fn chosen_folder_writes_the_folder_mode_and_its_path_together() {
    assert_eq!(
        patch(Edit::Patch(start_folder("/home/gm/Work"))),
        r#"{"startIn":"folder","startFolder":"/home/gm/Work"}"#
    );
}

#[test]
fn external_thumbnails_round_trips_every_stored_combination() {
    for mask in 0..8 {
        let (data, preview) = rows(
            "preview",
            &format!(
                r#"{{"preview":{{"thumbUsb":{},"thumbNetwork":{},"thumbPhone":{}}}}}"#,
                mask & 1 != 0,
                mask & 2 != 0,
                mask & 4 != 0,
            ),
        );
        let row = find(&preview, "preview.externalThumbnails");
        assert_eq!(row.selected, mask.to_string());
        assert_ne!(say(&row.value), "Custom");
        assert_eq!(pick(row, &data, 14, mask), Edit::Patch(data));
    }
}

#[test]
fn hidden_files_reselect_round_trips_every_stored_mask() {
    for mask in 0..4 {
        let data = crate::jsondoc::parse(&format!(
            r#"{{"hidden":{},"hiddenLast":{}}}"#,
            mask & 1 != 0,
            mask & 2 != 0
        ))
        .unwrap();
        let row = super::super::combined::row(&data, "hiddenFiles", "keys.toggleHidden", "");
        let expected = if mask == 2 {
            "0".to_owned()
        } else {
            mask.to_string()
        };
        assert_eq!(row.selected, expected);
        let current = row
            .values
            .iter()
            .position(|value| value == &row.selected)
            .unwrap();
        match super::pick(&row, &data, 14, current) {
            super::Edit::None => assert_eq!(mask, 2),
            super::Edit::Patch(patch) => {
                assert_ne!(mask, 2);
                assert_eq!(patch, data);
            }
            _ => panic!("expected a no-op or the same stored leaves"),
        }
    }
}
