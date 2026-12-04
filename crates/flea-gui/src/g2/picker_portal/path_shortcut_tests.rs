//! Ctrl+L leaves Filename for the location editor without treating filename text as listing keys.
use super::tests::fixture::fixture;
use gpui::{EntityInputHandler, TestAppContext};

#[gpui::test]
fn save_filename_ctrl_l_focuses_location(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/d","name":"draft.txt"}"#,
        None,
    );
    f.cx.run_until_parked();
    let field = f.read(|picker| picker.browse.filename.clone().unwrap());
    let path = f.update(|picker, cx| picker.browse.path_view(cx));
    f.cx.update(|window, cx| {
        assert!(
            field.read(cx).focus.is_focused(window),
            "save starts on Filename"
        );
    });
    // Colon is a legal filename character, not the listing's path shortcut.
    f.cx.simulate_keystrokes(":");
    f.cx.run_until_parked();
    let name = f.cx.update(|_, cx| field.read(cx).entry.text.clone());
    assert!(name.contains(':'));
    f.cx.update(|window, cx| assert!(!path.read(cx).holds_keyboard(window)));

    f.cx.simulate_keystrokes("ctrl-l");
    f.cx.run_until_parked();
    f.cx.update(|window, cx| {
        assert!(
            path.read(cx).holds_keyboard(window),
            "Ctrl+L focuses the location editor"
        );
        assert!(!field.read(cx).focus.is_focused(window));
        assert_eq!(field.read(cx).entry.text, name, "Filename stays unchanged");
    });
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
    assert!(
        f.written().is_none(),
        "the shortcut does not submit the save"
    );
}

#[gpui::test]
fn save_filename_ctrl_l_preserves_composition(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/d","name":"draft.txt"}"#,
        None,
    );
    f.cx.run_until_parked();
    let field = f.read(|picker| picker.browse.filename.clone().unwrap());
    let path = f.update(|picker, cx| picker.browse.path_view(cx));
    f.cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "にほん", None, window, cx);
            assert!(field.entry.marked.is_some());
        });
    });
    f.cx.run_until_parked();
    let before = f.cx.update(|_, cx| {
        let entry = &field.read(cx).entry;
        (
            entry.text.clone(),
            entry.selected.clone(),
            entry.marked.clone(),
        )
    });
    f.cx.simulate_keystrokes("ctrl-l");
    f.cx.run_until_parked();
    f.cx.update(|window, cx| {
        assert!(!path.read(cx).holds_keyboard(window));
        assert!(field.read(cx).focus.is_focused(window));
        let entry = &field.read(cx).entry;
        assert_eq!(
            (
                entry.text.clone(),
                entry.selected.clone(),
                entry.marked.clone()
            ),
            before
        );
    });
}
