//! Menu::pointer_moved, the one pointer entry every menu host calls, follows Highlight on hover.
use super::super::super::lines::Env;
use super::super::super::tests::{file_rows, window, WIDE};
use super::super::{Face, Outcome};
use crate::list::{hover_wash::HoverWash, Typeface};
use flea::i18n::{I18n, Paths};
use gpui::TestAppContext;

#[gpui::test]
fn pointer_moved_takes_a_row_and_opens_a_flyout_only_with_highlight_on_hover(
    cx: &mut TestAppContext,
) {
    let (handle, menu) = window(cx);
    let catalog = I18n::load(Paths {
        omarchy: "/nonexistent".into(),
        language_file: "/nonexistent".into(),
        catalogs: vec![crate::test_catalogs::english_only()],
    });
    let typeface = Typeface::omarchy_default();
    let env = Env {
        catalog: &catalog,
        preset: "default",
        key_hints: true,
        typeface: &typeface,
        inset: 4.,
    };
    for on in [false, true] {
        handle
            .update(cx, |_, window, cx| {
                cx.set_global(HoverWash(on));
                let mut menu = menu.borrow_mut();
                menu.open(Face::File, file_rows(), (40., 40.), WIDE, "a", &env, window);
                let card = menu.card.as_ref().expect("the menu is open");
                let parent = card
                    .entries
                    .iter()
                    .position(|entry| entry.action == "openWith")
                    .expect("the Open With row");
                let (x, y) = (card.frame.x + 30., card.row_screen_top(parent) + 10.);
                let outcome = menu.pointer_moved(x, y, &env, window, cx);
                let cursor = menu.card.as_ref().and_then(|card| card.cursor);
                let flyout = menu.flyout.as_ref().and_then(|flyout| flyout.parent);
                if on {
                    assert_eq!(outcome, Outcome::Redraw);
                    assert_eq!((cursor, flyout), (Some(parent), Some(parent)));
                } else {
                    assert_eq!(
                        outcome,
                        Outcome::Nothing,
                        "off, the pointer changes nothing"
                    );
                    assert_eq!(
                        (cursor, flyout),
                        (Some(0), None),
                        "the cursor stays and no flyout opens"
                    );
                }
            })
            .unwrap();
    }
}
