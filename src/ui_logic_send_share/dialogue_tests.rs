use super::*;
use crate::i18n::Paths;

#[path = "dialogue_transfer_tests.rs"]
mod transfer_tests;
use std::path::PathBuf;

fn english() -> I18n {
    let none = PathBuf::from("/nonexistent/flea-dialogue");
    I18n::load(Paths {
        omarchy: none.clone(),
        language_file: none,
        catalogs: Vec::new(),
    })
}

fn device(id: &str, name: &str, address: &str) -> Device {
    Device {
        id: id.into(),
        name: name.into(),
        address: address.into(),
    }
}

fn open() -> Dialogue {
    let mut card = Dialogue::default();
    assert_eq!(
        card.open(0, vec!["/home/gm/a.txt".into()]),
        vec![Effect::Scan]
    );
    card
}

#[test]
fn opening_asks_once_and_the_first_wait_reads_as_looking() {
    let card = open();
    assert!(card.opened);
    assert_eq!(card.phase, Phase::Looking);
    assert!(!card.phase.urgent());
    assert!(!card.phase.pickable());
    assert_eq!(card.caption(&english()), "Looking for devices…");
}

#[test]
fn an_answer_of_nothing_is_news_rather_than_a_failure() {
    let mut card = open();
    assert!(card.answer(false, true, None, Vec::new()));
    assert_eq!(card.phase, Phase::Empty);
    assert!(!card.phase.urgent());
    assert_eq!(card.caption(&english()), "no devices");
}

#[test]
fn a_refusal_keeps_the_backends_own_sentence() {
    let mut card = open();
    let reason = "LocalSend is already running. Close it, then try again.";
    card.answer(false, true, Some(reason.into()), Vec::new());
    assert_eq!(card.phase, Phase::Refused);
    assert!(!card.phase.urgent());
    assert_eq!(card.caption(&english()), reason);
}

#[test]
fn devices_keep_their_wire_identity_and_the_cursor_stops_at_the_ends() {
    let mut card = open();
    card.answer(
        false,
        true,
        None,
        vec![
            device("ip:192.0.2.1", "One", "192.0.2.1"),
            device("ip:192.0.2.2", "Two", "192.0.2.2"),
            device("ip:192.0.2.3", "Three", "192.0.2.3"),
        ],
    );
    assert_eq!(card.phase, Phase::Ready);
    assert_eq!(card.devices[0].label(), "One (192.0.2.1)");
    assert!(card.move_cursor(1));
    assert_eq!(card.cursor, 1);
    for _ in 0..6 {
        card.move_cursor(1);
    }
    assert_eq!(card.cursor, 2);
    for _ in 0..6 {
        card.move_cursor(-1);
    }
    assert_eq!(card.cursor, 0);
}

#[test]
fn a_device_that_went_away_lands_the_cursor_on_a_live_row() {
    let mut card = open();
    card.answer(
        false,
        true,
        None,
        vec![
            device("ip:192.0.2.1", "One", "192.0.2.1"),
            device("ip:192.0.2.2", "Two", "192.0.2.2"),
        ],
    );
    card.cursor = 1;
    assert!(card.answer(
        false,
        true,
        None,
        vec![device("ip:192.0.2.1", "One", "192.0.2.1")]
    ));
    assert_eq!(card.cursor, 0);
    assert!(card.answer(false, true, None, Vec::new()));
    assert_eq!(card.phase, Phase::Empty);
    assert!(card.devices.is_empty());
}

#[test]
fn a_refresh_keeps_the_selected_device_ready_and_interactive() {
    let mut card = open();
    let devices = vec![
        device("ip:192.0.2.1", "One", "192.0.2.1"),
        device("ip:192.0.2.2", "Two", "192.0.2.2"),
    ];
    card.answer(false, true, None, devices.clone());
    assert!(card.move_cursor(1));
    assert!(!card.answer(true, true, None, devices.clone()));
    assert_eq!(card.phase, Phase::Ready);
    assert!(card.phase.pickable());
    assert_eq!(card.devices, devices);
    assert_eq!(card.cursor, 1);
    let mut refreshed = devices;
    refreshed[0].name = "One refreshed".into();
    assert!(card.answer(false, true, None, refreshed));
    assert_eq!(card.phase, Phase::Ready);
    assert_eq!(card.cursor, 1);
    assert_eq!(card.devices[0].name, "One refreshed");
}

#[test]
fn a_closed_card_answers_nothing_at_all() {
    let mut card = Dialogue::default();
    assert_eq!(card.leave(), Vec::new());
    assert_eq!(card.scan_again(), Vec::new());
    assert!(!card.answer(
        true,
        true,
        Some("no".into()),
        vec![device("ip:1", "One", "1")]
    ));
    assert_eq!(card.confirm(), Vec::new());
    assert_eq!(card.backend_gone(), Vec::new());
}

#[test]
fn the_caption_says_the_transfer_and_says_nothing_over_a_device_list() {
    let i18n = english();
    let mut card = open();
    card.paths = vec!["/a/one.txt".into(), "/a/two.txt".into()];
    card.answer(false, true, None, vec![device("ip:1", "One", "1")]);
    assert_eq!(card.caption(&i18n), "");
    card.confirm();
    assert_eq!(card.caption(&i18n), "Sending 2 items to One with LocalSend");
}
