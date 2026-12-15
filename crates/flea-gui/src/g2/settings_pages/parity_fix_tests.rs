//! Search reaches Plugins, Places shows the rail's favourite statuses, a stale grip never lands, and Columns backs out.
use super::panel::{Press, Side};
use super::seams::Request;
use super::tests::panel;
use flea::ui_logic_settings_pages::{
    rows::{Kind, Row},
    Text,
};

fn plugin_rows() -> Vec<Row> {
    let row = |kind, id: &str, label: &str| Row {
        kind,
        id: id.into(),
        label: Text::data(label),
        ..Row::default()
    };
    vec![
        row(Kind::Group, "flea.shelf/", "Shelf"),
        row(Kind::Action, "flea.shelf/shelf.screenshots", "Screenshots"),
        row(Kind::Group, "flea.airdrop/", "AirDrop"),
    ]
}

#[test]
fn search_finds_a_plugin_setting_and_opens_its_page() {
    let mut panel = panel("{}");
    panel.facts.plugin_rows = plugin_rows();
    panel.query_changed("screensh".into());
    assert_eq!(panel.results.len(), 1, "{:?}", panel.results);
    panel.open_hit();
    assert_eq!(panel.section, "plugins");
    assert_eq!(panel.side, Side::Pane);
    assert_eq!(
        panel.take_requests(),
        [Request::OpenPlugin(
            "flea.shelf".into(),
            "shelf.screenshots".into()
        )]
    );
}

#[test]
fn search_finds_a_plugin_by_its_name_and_a_press_opens_it() {
    let mut panel = panel("{}");
    panel.facts.plugin_rows = plugin_rows();
    panel.query_changed("airdr".into());
    assert_eq!(panel.results.len(), 1);
    panel.press_hit(0, Press::Row);
    assert_eq!(panel.query, None);
    assert_eq!(
        panel.take_requests(),
        [Request::OpenPlugin("flea.airdrop".into(), String::new())]
    );
}

#[test]
fn places_shows_the_status_the_rail_inspected() {
    let mut panel =
        panel(r#"{"places":{"favourites":[{"label":"P","path":"/p"},{"label":"Q","path":"/q"}]}}"#);
    panel.facts.favourite_statuses = vec![Text::Empty, Text::data("Folder not found")];
    panel.show_section("places");
    let errors: Vec<Text> = panel
        .rows
        .iter()
        .filter(|row| row.kind == Kind::Favourite)
        .map(|row| row.error.clone())
        .collect();
    assert_eq!(errors, [Text::Empty, Text::data("Folder not found")]);
}

#[test]
fn a_grip_held_across_a_section_change_is_dropped() {
    let mut panel =
        panel(r#"{"places":{"favourites":[{"label":"P","path":"/p"},{"label":"Q","path":"/q"}]}}"#);
    panel.show_section("places");
    panel.grip = Some((1, 40.));
    panel.choose("view");
    assert_eq!(panel.grip, None);
    panel.show_section("places");
    panel.grip = Some((1, 40.));
    panel.show_section("places");
    assert_eq!(panel.grip, None, "a reopen starts with no grip");
}

#[test]
fn escape_on_columns_returns_to_view_and_escape_on_view_closes() {
    let mut panel = panel("{}");
    panel.show_section("columns");
    panel.key("escape", "", false);
    assert_eq!(panel.section, "view");
    assert!(panel.take_requests().is_empty());
    panel.key("escape", "", false);
    assert_eq!(panel.take_requests(), [Request::Close]);
}

#[test]
fn recent_is_never_stored_as_the_start_folder() {
    let mut panel = panel(r#"{"startIn":"home"}"#);
    panel.choose_start_folder("flea:recent");
    assert_eq!(panel.save_error, None);
    assert_eq!(
        panel
            .document()
            .get("startIn")
            .and_then(flea::jsondoc::Json::as_str),
        Some("home")
    );
    panel.choose_start_folder("/home/test/Work");
    assert_eq!(
        panel
            .document()
            .get("startFolder")
            .and_then(flea::jsondoc::Json::as_str),
        Some("/home/test/Work")
    );
}
