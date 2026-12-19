// Greyed rows hold no cursor and act on nothing, and a running update check is never sent twice.
use super::page::{Key, PluginsPage};
use super::page_tests::{builtins, checksums, go, opened, Recorder};
use super::seam::Effect;
use flea::ui_logic_plugin_settings::pages::{BACK_ID, UPDATE_ID};
use flea::ui_logic_plugin_settings::shelf::Pin;

// The Shelf's page, on or off, with one pinned folder.
fn shelf_page(wire: &Recorder, on: bool) -> PluginsPage {
    let state = format!(r#"{{"shelf":{{"enabled":{on}}}}}"#);
    let mut plugins = builtins(&state);
    let shelf = plugins.iter_mut().find_map(|p| p.shelf.as_mut()).unwrap();
    shelf.pins = vec![Pin {
        path: "/home/gm/Invoices".into(),
        name: "Invoices".into(),
        folder: true,
        missing: false,
    }];
    let mut page = opened(wire, plugins);
    go(&mut page, wire, "flea.shelf");
    page.key(Key::Enter, wire);
    page
}

fn at(page: &PluginsPage) -> String {
    page.rows()[page.cursor().unwrap()].id().to_string()
}

fn index(page: &PluginsPage, id: &str) -> usize {
    page.rows().iter().position(|r| r.id() == id).unwrap()
}

#[test]
fn the_cursor_skips_every_greyed_row_on_a_disabled_shelf() {
    let wire = Recorder::default();
    let mut page = shelf_page(&wire, false);
    assert_eq!(at(&page), "shelf.enabled");
    page.key(Key::Down, &wire);
    assert_eq!(
        at(&page),
        BACK_ID,
        "greyed rows and the Pinned action are passed over"
    );
    page.key(Key::Up, &wire);
    assert_eq!(at(&page), "shelf.enabled");
}

#[test]
fn a_disabled_shelf_neither_opens_its_pins_nor_pins_a_folder() {
    let wire = Recorder::default();
    let mut page = shelf_page(&wire, false);
    assert_eq!(page.click(index(&page, "pin:0"), &wire), Effect::None);
    assert_eq!(page.click(index(&page, "pinFolder"), &wire), Effect::None);
    assert_eq!(
        at(&page),
        "shelf.enabled",
        "a click on a greyed row moves nothing"
    );
    let wire = Recorder::default();
    let mut page = shelf_page(&wire, true);
    assert_eq!(
        page.click(index(&page, "pin:0"), &wire),
        Effect::Open("/home/gm/Invoices".into())
    );
    assert_eq!(
        page.click(index(&page, "pinFolder"), &wire),
        Effect::PinFolder
    );
}

#[test]
fn a_second_update_press_while_checking_sends_nothing() {
    let wire = Recorder::default();
    let mut page = opened(&wire, vec![checksums(true, None)]);
    go(&mut page, &wire, "mtorvik.checksums");
    page.key(Key::Enter, &wire);
    go(&mut page, &wire, UPDATE_ID);
    page.key(Key::Enter, &wire);
    page.key(Key::Enter, &wire);
    page.click(index(&page, UPDATE_ID), &wire);
    let updates = wire.lines.borrow();
    let count = updates
        .iter()
        .filter(|l| l.contains(r#""op":"update""#))
        .count();
    assert_eq!(count, 1, "{updates:?}");
}

#[test]
fn search_rows_name_every_plugin_and_its_controls_and_reveal_opens_one() {
    let wire = Recorder::default();
    let mut page = opened(&wire, builtins("{}"));
    let rows = page.search_rows();
    let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    assert!(ids.contains(&"flea.airdrop/"), "{ids:?}");
    assert!(ids.contains(&"flea.shelf/shelf.captureSources"), "{ids:?}");
    assert!(ids.contains(&"flea.shelf/pinFolder"), "{ids:?}");
    page.reveal("flea.shelf", "shelf.enabled");
    assert_eq!(page.title(), "Shelf");
    assert_eq!(at(&page), "shelf.enabled");
    page.reveal("nobody.here", "");
    assert_eq!(page.title(), "Shelf", "an unknown plugin opens nothing");
}
