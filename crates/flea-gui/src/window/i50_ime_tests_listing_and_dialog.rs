use super::*;

#[gpui::test]
fn i50_ime_root_listing_keys(cx: &mut TestAppContext) {
    let (handle, _read) = mounted(cx);
    let before = cursor(cx, handle);
    cx.simulate_keystrokes(handle.into(), "j");
    frame(cx, handle);
    assert_eq!(
        cursor(cx, handle),
        before + 1,
        "a single letter still moves the list"
    );
    cx.simulate_keystrokes(handle.into(), "k");
    frame(cx, handle);
    assert_eq!(cursor(cx, handle), before);
    // A filter composes and commits; the list's letters work again once it closes.
    open(cx, handle, Entry::Filter);
    compose(cx, handle, "に");
    commit(cx, handle, "に");
    cx.simulate_keystrokes(handle.into(), "escape");
    frame(cx, handle);
    cx.simulate_keystrokes(handle.into(), "escape");
    frame(cx, handle);
    assert_eq!(owner(cx, handle), None);
    let before = cursor(cx, handle);
    cx.simulate_keystrokes(handle.into(), "j");
    frame(cx, handle);
    assert_eq!(
        cursor(cx, handle),
        before + 1,
        "letters navigate after the composition"
    );
}

#[gpui::test]
fn i50_ime_root_blur_detaches_closed_dialog(cx: &mut TestAppContext) {
    let (handle, _read) = mounted(cx);
    // A dialog field composed, then its card closed with no key: the shared entry keeps the mark.
    edit(cx, handle, |shell, _, _| {
        let entry = &mut shell.rename.ime.entry;
        entry.begin("に");
        entry.marked = Some(0..entry.text.len());
        shell.keyboard.own_text(Some(Owner::Name));
    });
    frame(cx, handle);
    assert_eq!(owner(cx, handle), None, "a closed dialog owns nothing");
    let marked = edit(cx, handle, |shell, _, _| {
        shell.rename.ime.entry.marked.clone()
    });
    assert_eq!(marked, None, "the closed dialog's composition is let go");
}
