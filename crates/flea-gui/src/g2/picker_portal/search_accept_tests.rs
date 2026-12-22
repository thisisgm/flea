//! Issue 475: Shift+Enter on the picker's Search line keeps the results and chooses nothing, as the main window does.
use super::*;

#[gpui::test]
fn shift_enter_commits_the_search_and_chooses_nothing(cx: &mut TestAppContext) {
    for answered_first in [true, false] {
        let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
        let generation = start(&mut f);
        if answered_first {
            land(&mut f, generation, 2, "/d", &[FILE, FILE_2]);
        }
        f.cx.simulate_keystrokes("ctrl-enter");
        assert!(f.read(|picker| picker.search.owner.typing()));
        f.cx.simulate_keystrokes("shift-enter");
        assert!(f.read(|picker| {
            let owner = &picker.search.owner;
            owner.active() && !owner.typing() && picker.search.enter_after.is_none()
        }));
        if !answered_first {
            land(&mut f, generation, 2, "/d", &[FILE, FILE_2]);
        }
        assert!(f.checks.sent().is_empty(), "answered: {answered_first}");
        f.cx.simulate_keystrokes("down enter");
        f.cx.run_until_parked();
        let checks = f.checks.sent();
        assert_eq!(checks.len(), 1);
        assert!(checks[0].contains("/d/name2.txt"));
    }
}

#[gpui::test]
fn shift_enter_leaves_a_folder_choosers_line_and_an_empty_line_open(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
    let generation = start(&mut f);
    land(&mut f, generation, 2, "/d", &[FOLDER]);
    f.cx.simulate_keystrokes("shift-enter");
    assert!(f.read(|picker| picker.search.owner.typing()));
    assert!(
        f.checks.sent().is_empty(),
        "the line never chooses a folder"
    );

    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    start(&mut f);
    f.cx.simulate_keystrokes("backspace backspace backspace backspace shift-enter");
    assert!(f.read(|picker| {
        let owner = &picker.search.owner;
        owner.typing() && owner.session.query.is_empty()
    }));
}
