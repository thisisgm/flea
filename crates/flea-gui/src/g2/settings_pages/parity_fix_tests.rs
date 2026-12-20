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
        row(
            Kind::Action,
            "flea.shelf/shelf.captureSources",
            "Recent captures",
        ),
        row(Kind::Group, "flea.airdrop/", "AirDrop"),
    ]
}

#[test]
fn search_finds_a_plugin_setting_and_opens_its_page() {
    let mut panel = panel("{}");
    panel.facts.plugin_rows = plugin_rows();
    panel.query_changed("recent captures".into());
    assert_eq!(panel.results.len(), 1, "{:?}", panel.results);
    panel.open_hit();
    assert_eq!(panel.section, "plugins");
    assert_eq!(panel.side, Side::Pane);
    assert_eq!(
        panel.take_requests(),
        [Request::OpenPlugin(
            "flea.shelf".into(),
            "shelf.captureSources".into()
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
fn language_page_keeps_its_selection_in_sync_and_returns_to_about() {
    use flea::ui_logic_settings_pages::pages::section_index;

    let mut panel = super::geometry_tests::settings_in("en");
    assert_eq!(section_index("columns"), section_index("view"));
    assert_eq!(section_index("language"), section_index("about"));
    panel.show_section("language");
    assert_eq!(panel.title(), "About");
    assert_eq!(panel.rows[panel.cursor].id, "backAbout");
    assert_eq!(
        super::option_icons::name(&panel.rows[panel.cursor]),
        "arrow-left"
    );

    let index_of = |panel: &super::panel::Panel, id: &str| {
        panel.rows.iter().position(|row| row.id == id).unwrap()
    };
    let english = index_of(&panel, "language:en");
    let german = index_of(&panel, "language:de");
    assert!(panel.rows[english].on);
    panel.press(english, Press::Row);
    assert!(panel.take_requests().is_empty());
    panel.press(german, Press::Row);
    assert_eq!(panel.take_requests(), [Request::Host("language:de".into())]);

    let german_catalog = crate::row::fit_tests::catalog("de");
    panel.set_catalog(german_catalog);
    assert_eq!(panel.section, "language");
    assert!(!panel.rows[index_of(&panel, "language:en")].on);
    assert!(panel.rows[index_of(&panel, "language:de")].on);

    panel.key("escape", "", false);
    assert_eq!(panel.section, "about");
    assert!(panel.take_requests().is_empty());
    panel.show_section("language");
    panel.key("enter", "", false);
    assert_eq!(panel.section, "about");
}

#[test]
fn omarchy_about_keeps_one_searchable_language_action() {
    use flea::ui_logic_settings_pages::pages::section_index;

    let mut panel = super::geometry_tests::settings_in("en");
    assert!(!panel.catalog.can_set_language());
    panel.show_section("about");
    assert!(!panel.rows.iter().any(|row| row.id == "openLanguage"));
    panel.query_changed("language".into());
    let about = section_index("about");
    let hits: Vec<_> = panel
        .results
        .iter()
        .filter(|group| group.section == about)
        .flat_map(|group| &group.hits)
        .map(|hit| &panel.everything_rows(about)[hit.row])
        .collect();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "language");
    assert_eq!(hits[0].kind, Kind::Action);
    let row = panel
        .rows
        .iter()
        .position(|row| row.id == "language")
        .unwrap();
    panel.activate(row);
    assert_eq!(panel.take_requests(), [Request::Host("language".into())]);
}

#[test]
fn standalone_about_opens_the_language_subpage() {
    use flea::i18n::{I18n, Paths};
    use std::path::PathBuf;

    let missing = PathBuf::from("/nonexistent/flea-standalone-settings-test");
    let catalog = std::sync::Arc::new(I18n::load_for_session(
        Paths {
            omarchy: missing.clone(),
            language_file: missing.join("language"),
            catalogs: Vec::new(),
        },
        Some(vec![("LANG".into(), "en_US.UTF-8".into())]),
        Some(missing.join("flea/language")),
    ));
    assert!(catalog.can_set_language());
    let mut panel = panel("{}");
    panel.set_catalog(catalog);
    panel.show_section("about");
    assert!(!panel.rows.iter().any(|row| row.id == "language"));
    let open = panel
        .rows
        .iter()
        .position(|row| row.id == "openLanguage")
        .expect("standalone About replaces language with openLanguage");
    assert_eq!(panel.rows[open].kind, Kind::Action);
    panel.activate(open);
    assert_eq!(panel.section, "language");
    assert_eq!(panel.title(), "About");
    assert_eq!(panel.rows[0].id, "backAbout");
    assert!(panel
        .rows
        .iter()
        .any(|row| row.id == "language:en" && row.on));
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
