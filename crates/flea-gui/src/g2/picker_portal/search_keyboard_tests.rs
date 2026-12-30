use super::{land, reply, start_query, FOLDER};
use crate::g2::file_search::Search;
use crate::g2::picker_portal::{ey313_tests::draw, tests::fixture::fixture};
use gpui::TestAppContext;

#[gpui::test]
fn home_and_folder_entry_keys_leave_query_text_alone(cx: &mut TestAppContext) {
    for key in ["ctrl-f", "/"] {
        let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
        reply(&mut f, r#"{"t":"listed","n":1,"path":"/d","listing":1}"#);
        reply(
            &mut f,
            &format!(r#"{{"t":"rows","start":0,"rows":[{FOLDER}],"listing":1}}"#),
        );
        let focus = f.read(|p| p.focus.clone());
        f.cx.update(|window, cx| window.focus(&focus, cx));
        f.cx.simulate_keystrokes(key);
        draw(&mut f);
        if key == "ctrl-f" {
            let listing = f.read(|p| p.browse.listing.clone());
            assert!(!listing.read_with(&f.cx, |view, _| view.keyboard_focused()));
        }
        f.cx.simulate_keystrokes("shift-`->~ l->l");
        assert_eq!(f.read(|p| p.listing.location.clone()), "/d");
        if key == "ctrl-f" {
            assert_eq!(f.read(|p| p.search.owner.entry.borrow().text.clone()), "~l");
        } else {
            assert_eq!(f.read(|p| p.find.entry.text.clone()), "~l");
        }
        f.cx.simulate_keystrokes("escape alt-home");
        assert_eq!(f.read(|p| p.listing.location.clone()), "/home/test");
    }
}

#[gpui::test]
fn result_confirmation_uses_current_search_paths_from_recent(cx: &mut TestAppContext) {
    for (key, operation) in [("ctrl-enter", "mark"), ("shift-enter", "select")] {
        let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
        f.update(|p, cx| p.open_folder("flea:recent", cx));
        reply(
            &mut f,
            r#"{"t":"listed","n":0,"path":"/","listing":1,"pickerGen":2}"#,
        );
        reply(&mut f, r#"{"t":"rows","start":0,"rows":[],"listing":1}"#);
        let old = start_query(&mut f, "ctrl-f", "a");
        land(&mut f, old, 2, "/old", &[FOLDER]);
        f.cx.simulate_keystrokes("backspace ctrl-enter shift-enter");
        let empty = f.read(|p| {
            assert!(p.search.owner.typing());
            assert!(p.search.owner.session.query.is_empty());
            p.search.owner.session.r#gen
        });
        land(&mut f, empty, 3, "/home/test", &[FOLDER]);
        let (cancel, listing) = f.read(|p| (p.chrome.cancel.clone(), p.focus.clone()));
        f.cx.update(|window, cx| window.focus(&cancel, cx));
        f.cx.simulate_keystrokes("ctrl-enter");
        assert!(f.checks.sent().is_empty());
        f.cx.update(|window, cx| window.focus(&listing, cx));

        f.cx.simulate_input("b");
        assert_eq!(f.read(|p| p.search.owner.session.query.clone()), "b");
        // Commit through the same handoff as a result press, while its new rows are pending.
        f.update(|p, cx| p.search_update(None, Search::commit_result_press, cx));
        assert!(!f.read(|p| p.search.owner.typing()));
        land(&mut f, old, 4, "/stale", &[FOLDER]);
        f.cx.simulate_keystrokes("ctrl-enter shift-enter right");
        assert!(f.checks.sent().is_empty());
        assert_eq!(f.read(|p| p.listing.location.clone()), "flea:recent");

        let current = f.read(|p| p.search.owner.session.r#gen);
        land(&mut f, current, 5, "/home/test", &[FOLDER]);
        f.cx.simulate_keystrokes(key);
        let checks = f.checks.sent();
        assert_eq!(checks.len(), 1, "{checks:?}");
        assert!(checks[0].contains(&format!(r#""op":"{operation}""#)));
        assert!(checks[0].contains(r#""/home/test/folder""#));
        assert_eq!(f.read(|p| p.listing.location.clone()), "flea:recent");
    }
}
