//! The Columns page: a shown column moves by its grip or Shift+J and Shift+K into "columnOrder", and the cursor keeps its column.
use super::panel::{Panel, Press};
use super::tests::{panel, press};
use flea::jsondoc::render;

fn stored(panel: &Panel, key: &str) -> String {
    panel
        .document()
        .get(key)
        .map(|value| render(value).split_whitespace().collect())
        .unwrap_or_default()
}

fn at(panel: &Panel, id: &str) -> usize {
    panel.rows.iter().position(|row| row.id == id).unwrap()
}

fn listed(panel: &Panel) -> Vec<&str> {
    panel
        .rows
        .iter()
        .filter_map(|row| row.id.strip_prefix("column:"))
        .collect()
}

#[test]
fn a_shown_column_dragged_by_its_grip_writes_the_draw_order() {
    let mut panel = panel(r#"{"columns":["name","mode","size","date"]}"#);
    panel.show_section("columns");
    // Mode dragged two rows down lands after Modified; the cursor follows it to its new row.
    panel.press(at(&panel, "column:mode"), Press::Drag(2));
    assert_eq!(
        stored(&panel, "columnOrder"),
        r#"["size","date","mode","kind"]"#
    );
    assert_eq!(listed(&panel), ["size", "date", "mode", "kind"]);
    assert_eq!(panel.rows[panel.cursor].id, "column:mode");
    // Past the top it stops first; "columns" itself never changes.
    panel.press(at(&panel, "column:mode"), Press::Drag(-9));
    assert_eq!(
        stored(&panel, "columnOrder"),
        r#"["mode","size","date","kind"]"#
    );
    assert_eq!(
        stored(&panel, "columns"),
        r#"["name","mode","size","date"]"#
    );
    // A hidden column has no place among the shown to move from.
    panel.press(at(&panel, "column:kind"), Press::Drag(-1));
    assert_eq!(
        stored(&panel, "columnOrder"),
        r#"["mode","size","date","kind"]"#
    );
}

#[test]
fn shift_j_and_shift_k_move_the_shown_column_under_the_cursor() {
    let mut panel = panel(r#"{"columns":["name","size","date"]}"#);
    panel.show_section("columns");
    panel.cursor = at(&panel, "column:size");
    panel.key("j", "J", true);
    // The hidden Mode and Kind keep their places around the two that traded.
    assert_eq!(
        stored(&panel, "columnOrder"),
        r#"["mode","date","size","kind"]"#
    );
    assert_eq!(panel.rows[panel.cursor].id, "column:size");
    panel.key("k", "K", true);
    assert_eq!(
        stored(&panel, "columnOrder"),
        r#"["mode","size","date","kind"]"#
    );
}

#[test]
fn a_toggle_keeps_the_cursor_and_never_writes_an_order() {
    let mut panel = panel(r#"{"columns":["name","size","date"]}"#);
    panel.show_section("columns");
    panel.cursor = at(&panel, "column:size");
    // Hidden, Size moves below Modified; shown again, it is appended to "columns" yet lists and draws before Modified.
    press(&mut panel, &["space"]);
    assert_eq!(panel.rows[panel.cursor].id, "column:size");
    assert_eq!(listed(&panel), ["date", "mode", "size", "kind"]);
    press(&mut panel, &["space"]);
    assert_eq!(stored(&panel, "columns"), r#"["name","date","size"]"#);
    assert_eq!(listed(&panel), ["size", "date", "mode", "kind"]);
    assert_eq!(stored(&panel, "columnOrder"), "");
}

#[test]
fn a_held_grip_follows_its_column_when_the_rows_reorder() {
    let mut panel = panel(r#"{"columns":["name","size","date"]}"#);
    panel.show_section("columns");
    panel.cursor = at(&panel, "column:size");
    panel.grip = Some((panel.cursor, 40.));
    // Shift+J moves Size below Modified while its grip is still held.
    panel.key("j", "J", true);
    assert_eq!(listed(&panel), ["date", "size", "mode", "kind"]);
    let (index, from) = panel.grip.expect("the grip is still held");
    assert_eq!((panel.rows[index].id.as_str(), from), ("column:size", 40.));
    // Released a row up, Size returns above Modified; Modified, now on Size's old row, never moves.
    panel.press(index, Press::Drag(-1));
    assert_eq!(
        stored(&panel, "columnOrder"),
        r#"["mode","size","date","kind"]"#
    );
}
