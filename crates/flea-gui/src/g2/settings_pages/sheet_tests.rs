//! tests/sheet-query.qml: the sheet's query reads back as typed, a dead menu row refuses Enter, and the pointer runs a result.
use super::seams::Request;
use super::sheet::{Sheet, Sources};
use super::tests::english;
use flea::ui_logic_settings_pages::{
    sheet::{Decision, MenuEntry},
    Text,
};

fn typed(sheet: &mut Sheet, word: &str) {
    for letter in word.chars() {
        let text = letter.to_string();
        sheet.key(&text, &text);
    }
}

#[test]
fn typing_reads_back_whole_and_backspace_takes_one_character_at_a_time() {
    let mut sheet = Sheet::new("default", english(), Sources::default());
    typed(&mut sheet, "tag");
    assert_eq!(sheet.query, "tag");
    let steps: Vec<String> = (0..3)
        .map(|_| {
            sheet.key("backspace", "");
            sheet.query.clone()
        })
        .collect();
    assert_eq!(steps.join("|"), "ta|t|");
    assert!(
        sheet.requests.is_empty(),
        "the last one leaves the resting sheet open"
    );
}

fn permissions(disabled: bool) -> Sources {
    let entry = MenuEntry {
        label: Text::data("Permissions"),
        action: "permissions".into(),
        disabled,
        reason: if disabled {
            Text::data("Nothing selected")
        } else {
            Text::Empty
        },
        ..Default::default()
    };
    Sources {
        menus: vec![entry],
        ..Sources::default()
    }
}

#[test]
fn a_live_menu_row_runs_through_the_menu_and_a_dead_one_refuses_enter() {
    let mut sheet = Sheet::new("default", english(), permissions(false));
    typed(&mut sheet, "perm");
    let at = sheet
        .ranked
        .iter()
        .position(|row| row.label.resolve(&sheet.catalog) == "Permissions")
        .expect("Permissions is listed");
    assert!(!sheet.ranked[at].disabled);
    sheet.click(at);
    assert_eq!(
        sheet.decided,
        Some(Decision::Menu {
            menu_action: "permissions".into(),
            leaf: String::new()
        })
    );
    assert_eq!(sheet.requests, [Request::Close]);
    let mut sheet = Sheet::new("default", english(), permissions(true));
    typed(&mut sheet, "perm");
    let at = sheet
        .ranked
        .iter()
        .position(|row| row.label.resolve(&sheet.catalog) == "Permissions")
        .expect("Permissions is listed");
    assert!(sheet.ranked[at].disabled);
    assert_eq!(
        sheet.ranked[at].reason.resolve(&sheet.catalog),
        "Nothing selected"
    );
    sheet.click(at);
    assert_eq!(sheet.decided, None);
    assert!(
        sheet.requests.is_empty(),
        "Enter is refused and the sheet stays open"
    );
}

#[test]
fn the_sheet_scrolls_only_as_far_as_the_keyboard_result_needs() {
    let mut sheet = Sheet::new("default", english(), Sources::default());
    typed(&mut sheet, "e");
    let count = sheet.ranked.len();
    assert!(count > 10, "{count}");
    for _ in 1..count {
        sheet.key("down", "");
    }
    assert_eq!(sheet.cursor, count - 1);
    assert!(sheet.requests.is_empty(), "navigation runs nothing");
    sheet.reveal(250., 25.);
    assert_eq!(sheet.scroll, count as f32 * 25. - 250.);
    for _ in 1..count {
        sheet.key("up", "");
    }
    sheet.reveal(250., 25.);
    assert_eq!(sheet.scroll, 0.);
    sheet.click(count);
    assert_eq!(sheet.cursor, 0, "a row past the list is no row");
}

// checkTop: the card sits where the board puts it at 1100 by 700, stays inside a short window, and takes nothing from the sheet's state.
#[test]
fn the_card_takes_its_place_from_the_window_alone() {
    use super::sheet_view::{card_rect, SHEET_H, SHEET_W};
    assert_eq!(card_rect(1100., 700.), (236., 8., SHEET_W, SHEET_H));
    assert_eq!(card_rect(1100., 1400.), (236., 358., SHEET_W, SHEET_H));
    assert_eq!(card_rect(600., 400.), (8., 8., 584., 384.));
    assert_eq!(card_rect(10., 10.), (5., 5., 0., 0.));
}

// The Mac sheet's query "ctrl-i" finds Properties by its keycap, bare and under a keyboard group's labels.
#[test]
fn the_mac_sheet_query_ctrl_i_finds_properties() {
    use flea::keys::display::KeycapSnapshot;
    let german =
        KeycapSnapshot::from_group_name("German", 0, 1).expect("a group the keycap table knows");
    for keycaps in [None, Some(german)] {
        let mut sheet = Sheet::new("mac", english(), Sources::default());
        sheet.set_keycaps(keycaps);
        typed(&mut sheet, "ctrl-i");
        assert_eq!(sheet.query, "ctrl-i");
        let found: Vec<_> = sheet
            .ranked
            .iter()
            .filter(|row| row.action == "properties")
            .collect();
        assert_eq!(
            found.len(),
            1,
            "{:?}",
            sheet.ranked.iter().map(|row| &row.keys).collect::<Vec<_>>()
        );
        assert_eq!(found[0].keys, "ctrl-i");
        assert_eq!(found[0].label.resolve(&sheet.catalog), "Properties");
    }
}
