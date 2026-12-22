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

#[test]
fn mirrored_sheet_field_paints_carets_and_selection_with_the_shaped_line() {
    use crate::presentation::frame_gate::capture;
    use gpui::{px, Bounds, Pixels};

    let mut f = Fixture::new();
    f.language(2, true);
    f.open.cx.update(|window, _| window.activate_window());
    f.press("ctrl-f");
    for (query, rtl) in [("\u{0646}\u{0633}\u{062e}", true), ("copy", false)] {
        f.search(query);
        let middle = query.char_indices().nth(1).unwrap().0;
        for key in ["end", "home", "shift-right"] {
            f.press(key);
            let cx = &mut f.open.cx;
            let (scale, quads) = capture(cx);
            let viewport = cx.update(|window, _| window.viewport_size().width);
            f.open.view.read_with(cx, |view, _| {
                let editor = &view.editor;
                let drawn = editor.drawn.borrow();
                let text = drawn.bounds.unwrap();
                let run = drawn.line.run.as_ref().unwrap();
                let width = run.line().width;
                let visible = |band: Bounds<Pixels>| {
                    let mut band = band;
                    // A short mirrored line retains two pixels at the right of its input box.
                    let field_right = text.left() + width + px(2.);
                    band.origin.x += viewport - field_right - (field_right - text.size.width);
                    let expected = band.scale(scale);
                    quads.iter().any(|quad| {
                        [
                            (quad.bounds.left(), expected.left()),
                            (quad.bounds.right(), expected.right()),
                            (quad.bounds.top(), expected.top()),
                            (quad.bounds.bottom(), expected.bottom()),
                        ]
                        .into_iter()
                        .all(|(actual, expected)| (actual.0 - expected.0).abs() <= 1.)
                    })
                };
                if key == "shift-right" {
                    assert_eq!(editor.entry.selected, 0..middle);
                    let selection = drawn.selection.unwrap();
                    assert!(selection.size.width > px(3.) && selection.size.width < width);
                    assert_eq!(selection.left() > text.left(), rtl);
                    assert!(visible(selection), "missing selection (RTL text: {rtl})");
                    assert!(drawn.caret.is_none());
                } else {
                    let caret = drawn
                        .caret
                        .unwrap_or_else(|| panic!("missing caret at {key} (RTL text: {rtl})"));
                    let at_right = (key == "home") == rtl;
                    let offset = if at_right { width } else { px(0.) };
                    assert_eq!(caret.left(), text.left() + offset + px(1.));
                    assert!(visible(caret), "missing caret at {key} (RTL text: {rtl})");
                }
            });
        }
    }
}
