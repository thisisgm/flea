//! A card that esc closes covers the strip: nothing that says esc dismisses draws under it, or comes back after it.
use super::english;
use crate::ui_logic_status_feedback::messages::{Messages, ERROR_MS, MESSAGE_MS};
use crate::ui_logic_status_feedback::status::Hint;

const SAID: &str = "Flea cannot unlock FileVault, so open Backup on a Mac.";

#[test]
fn a_card_opening_takes_the_explained_notice_and_its_esc_hint_for_good() {
    let catalog = english();
    let mut bar = Messages::new("default");
    bar.explain(SAID, Hint::Dismiss, 0);
    assert!(bar.line(&catalog, "").hint.contains("esc dismisses"));
    bar.cover(true, 10);
    let line = bar.line(&catalog, "");
    assert_eq!((line.primary.as_str(), line.hint.as_str()), ("", ""));
    assert_eq!(bar.shown().text, "");
    bar.cover(false, 20);
    let line = bar.line(&catalog, "");
    assert_eq!(
        (line.primary.as_str(), line.hint.as_str()),
        ("", ""),
        "it does not come back when the card closes"
    );
}

#[test]
fn a_card_opening_takes_every_standing_error_for_good() {
    let catalog = english();
    let mut bar = Messages::new("default");
    bar.say("Backup could not be mounted.", true, "", Hint::None, 0);
    bar.say("Archive could not be mounted.", true, "", Hint::None, 0);
    assert!(bar.line(&catalog, "").hint.contains("esc dismisses"));
    bar.cover(true, 10);
    assert!(!bar.shown().is_error);
    assert_eq!(bar.line(&catalog, "").hint, "");
    bar.cover(false, 20);
    assert!(bar.errors().is_empty());
    assert_eq!(bar.shown().text, "");
}

#[test]
fn an_error_said_under_the_card_waits_unclocked_then_takes_its_whole_time() {
    let catalog = english();
    let mut bar = Messages::new("default");
    bar.cover(true, 0);
    bar.say("Eject failed.", true, "", Hint::None, 100);
    assert_eq!(
        bar.shown().text,
        "",
        "nothing that esc names draws under the card"
    );
    assert_eq!(bar.line(&catalog, "").hint, "");
    assert_eq!(bar.next_deadline(), None, "its clock waits for the card");
    bar.tick(100 + 2 * ERROR_MS);
    bar.cover(false, 50_000);
    assert_eq!(bar.shown().text, "Eject failed.");
    assert!(bar.line(&catalog, "").hint.contains("esc dismisses"));
    assert_eq!(bar.next_deadline(), Some(50_000 + ERROR_MS));
}

#[test]
fn a_plain_notice_keeps_drawing_under_the_card() {
    let mut bar = Messages::new("default");
    bar.say("Renamed to notes.txt", false, "", Hint::None, 0);
    bar.cover(true, 10);
    assert_eq!(bar.shown().text, "Renamed to notes.txt");
    assert_eq!(bar.next_deadline(), Some(10 + MESSAGE_MS));
    bar.cover(true, 20);
    assert_eq!(
        bar.next_deadline(),
        Some(10 + MESSAGE_MS),
        "only an edge touches the strip"
    );
}
