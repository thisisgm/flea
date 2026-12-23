//! A paste made over committed Search results owns the keys until its row is found, though it leaves the search on the way.
use super::super::paste_tests::{listed, paste, peek, peeked, FILE as REGULAR, OPEN};
use super::*;

// Commits a search, pastes a file of the folder searched and restores that folder's rows, with its locate still unanswered.
fn waiting<'a>(cx: &'a mut TestAppContext, name: &str) -> Fixture<'a> {
    let mut f = fixture(cx, OPEN, None);
    let generation = start(&mut f);
    land(&mut f, generation, 2, "/d", &[FILE]);
    click_first_row(&mut f);
    assert!(!f.read(|picker| picker.search.owner.typing()));
    let path = format!("/d/{name}");
    assert_eq!(paste(&mut f, &path), [peek(&path)]);
    peeked(&mut f, &path, REGULAR);
    assert!(!f.read(|picker| picker.search.owner.active()));
    listed(&mut f, "/d");
    let sent = f.listing.sent();
    let locate = format!(r#"{{"c":"locate","path":"{path}"}}"#);
    assert_eq!(sent.last(), Some(&locate), "{sent:?}");
    assert_eq!(f.read(|picker| picker.listing.cursor), 0);
    f
}

fn located(f: &mut Fixture, name: &str, index: usize) {
    let line = format!(r#"{{"t":"located","directory":"/d","path":"/d/{name}","index":{index}}}"#);
    reply(f, &line);
}

#[gpui::test]
fn enter_never_answers_with_the_restored_row_before_the_pasted_one(cx: &mut TestAppContext) {
    for enter in ["enter", "shift-enter", "ctrl-enter"] {
        let mut f = waiting(cx, "b c.txt");
        f.cx.simulate_keystrokes(enter);
        assert!(f.checks.sent().is_empty(), "{enter}: {:?}", f.checks.sent());
        assert!(f.written().is_none(), "{enter}");
        located(&mut f, "b c.txt", 1);
        assert_eq!(f.read(|picker| picker.listing.cursor), 1, "{enter}");
        assert!(f.checks.sent().is_empty(), "{enter}: the row is only shown");
        f.cx.simulate_keystrokes("enter");
        let checks = f.checks.sent();
        assert!(
            checks.len() == 1 && checks[0].contains("/d/b c.txt"),
            "{checks:?}"
        );
    }
}

#[gpui::test]
fn a_newer_key_press_or_paste_keeps_its_own_cursor(cx: &mut TestAppContext) {
    let mut f = waiting(cx, "a.txt");
    f.cx.simulate_keystrokes("down");
    located(&mut f, "a.txt", 0);
    assert_eq!(f.read(|picker| picker.listing.cursor), 1, "Down");

    let mut f = waiting(cx, "b c.txt");
    assert!(paste(&mut f, "/d/a\n/d/b").is_empty());
    located(&mut f, "b c.txt", 1);
    assert_eq!(f.read(|picker| picker.listing.cursor), 0, "a later paste");
}
