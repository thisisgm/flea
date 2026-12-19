//! An offer names the owner a key press would find: in a mirrored window, and only while the preset and direction it was made under last.
use super::*;
use crate::window::locale::Snapshot;
use flea::i18n::{I18n, Paths};
use gpui::{Capslock, Keystroke, Modifiers};
use std::sync::Arc;

// The fixture keyboard with the two arrows a mirrored window reads the other way.
fn arrows(held: Modifiers, caps: Capslock) -> Option<Vec<(Keystroke, Modifiers)>> {
    let mut keys = samples(held, caps)?;
    for key in ["left", "right"] {
        let keystroke = Keystroke {
            key: key.into(),
            modifiers: held,
            ..Default::default()
        };
        keys.push((keystroke, held));
    }
    Some(keys)
}

impl Fixture {
    // The keycaps fixture's Arabic, which its locale registry gives the rtl direction, or English again.
    fn language(&mut self, revision: u64, arabic: bool) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../src/keys/fixtures/keycaps");
        let catalog = if arabic {
            I18n::load(Paths {
                omarchy: root.clone(),
                language_file: root.join("language-ar"),
                catalogs: vec![root.join("catalogs")],
            })
        } else {
            crate::test_catalogs::english()
        };
        assert_eq!(catalog.locale().right_to_left, arabic);
        let open = &mut self.open;
        let update = open.handle.update(&mut open.cx, |root, _, cx| {
            root.shell.update(cx, |shell, cx| {
                let catalog = Arc::new(catalog);
                shell.apply_locale(Snapshot { revision, catalog }, cx);
            });
        });
        update.unwrap();
        open.cx.run_until_parked();
        draw(&mut open.cx);
        let mirrored = open.cx.update(|window, _| window.layout_mirrored());
        assert_eq!(mirrored, arabic);
    }

    fn arrow(&self, key: &str, mask: u8) -> Option<(String, bool)> {
        self.open.view.read_with(&self.open.cx, |view, _| {
            let board = view.sheet.keyboard.as_ref().unwrap();
            let cap = board.cap_of(key, None)?;
            let mut bound = board.bound.iter();
            let found = bound.find(|b| b.cap == cap && b.mask == mask)?;
            Some((found.action.clone(), found.user))
        })
    }
}

#[test]
fn a_mirrored_window_moves_each_arrow_from_the_action_it_runs_there() {
    let mut f = Fixture::new();
    f.reopen(arrows);
    assert_eq!(f.arrow("left", 0), Some(("parent".into(), false)));
    f.language(2, true);
    // Mirrored, Left reads as Right: it pages forward and Right climbs to the parent.
    assert_eq!(f.arrow("left", 0), Some(("pageForward".into(), false)));
    assert_eq!(f.arrow("right", 0), Some(("parent".into(), false)));
    f.record("settings");
    f.press("left");
    assert!(f.shows("sheet-replace"));
    f.press("enter");
    // The offer once named Parent, the unmirrored owner: the entry then took nothing from the key a press runs,
    // and Left went on paging forward.
    let text = f.contents();
    assert!(
        text.contains("key = \"Left\"") && text.contains("replaces = \"pageForward\""),
        "{text}"
    );
    assert_eq!(f.arrow("left", 0), Some(("settings".into(), true)));
    assert_eq!(f.arrow("right", 0), Some(("parent".into(), false)));
    f.record("rename");
    f.press("right");
    assert!(f.shows("sheet-replace"));
    f.press("enter");
    let text = f.contents();
    assert!(
        text.contains("key = \"Right\"") && text.contains("replaces = \"parent\""),
        "{text}"
    );
    assert_eq!(f.arrow("right", 0), Some(("rename".into(), true)));
    assert_eq!(f.arrow("left", 0), Some(("settings".into(), true)));
}

#[test]
fn an_offer_ends_unwritten_when_the_window_turns_around_under_it() {
    let mut f = Fixture::new();
    f.reopen(arrows);
    f.language(2, true);
    let before = f.contents();
    f.record("settings");
    // Mirrored, Ctrl+Left opens in place. Turned back, the same key closes in place: the offer is for another owner.
    f.press("ctrl-left");
    assert!(f.shows("sheet-replace"));
    f.language(3, false);
    assert!(f.shows("sheet-recording") && !f.shows("sheet-replace"));
    f.press("enter");
    assert_eq!(f.contents(), before);
    assert_eq!(
        f.arrow("left", keys::CONTROL),
        Some(("closeInPlace".into(), false))
    );
}

#[test]
fn an_offer_ends_unwritten_when_the_preset_changes_under_it() {
    let mut f = Fixture::new();
    let before = f.contents();
    f.record("settings");
    f.press("ctrl-c");
    assert!(f.shows("sheet-replace"));
    // Another preset may give ctrl-c to another action than the one the offer names.
    f.open.view.update(&mut f.open.cx, |view, cx| {
        view.sheet.set_preset("vim");
        cx.notify();
    });
    draw(&mut f.open.cx);
    assert!(f.shows("sheet-recording") && !f.shows("sheet-replace"));
    f.press("enter");
    assert!(!f.shows("sheet-recording"));
    assert_eq!(f.contents(), before);
    // A fresh offer under the new preset is written as before.
    f.record("settings");
    f.press("ctrl-c");
    f.click("sheet-replace");
    assert!(f.contents().contains("replaces = \"copy\""));
}
