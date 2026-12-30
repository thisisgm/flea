use super::*;

#[gpui::test]
fn ey194_a_trash_answered_during_a_watch_reread_still_selects_the_replacement(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_root_with(cx, r#""keys":"default","view":"list""#, None);
    let mut rows = ten();
    land(&shell, &mut cx, "/files", rows.clone(), 1);
    set_cursor(&shell, &mut cx, 2);
    let mut sent = wire(&shell, &mut cx);
    cx.simulate_keystrokes("d d");
    assert_eq!(sent().len(), 1);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let _ = shell.step(0, Step::Refresh(None), window, cx);
        })
    });
    reply(&shell, &mut cx, r#"{"t":"trashed","ok":1,"failed":0}"#);
    rows.remove(2);
    land(&shell, &mut cx, "/files", rows.clone(), 2);
    land(&shell, &mut cx, "/files", rows, 3);
    let (cursor, selected) = shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        (host.pane.cursor, host.selected.clone())
    });
    assert_eq!(
        (cursor, selected),
        (2, vec![2]),
        "the replacement row stays selected"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
