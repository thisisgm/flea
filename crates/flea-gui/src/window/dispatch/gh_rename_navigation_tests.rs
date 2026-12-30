use super::*;

#[gpui::test]
fn gh265_navigation_answers_around_a_delayed_rename(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = ready(cx, "default");
    cx.update(|window, _| window.activate_window());
    let cursor = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.cursor)
    };
    cx.simulate_keystrokes("f2");
    draw(&mut cx);
    cx.simulate_input("draft");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&mut lines).len(), 1, "the rename is out");
    // The reply is held: Down while the request is out, recorded as observed.
    cx.simulate_keystrokes("up");
    draw(&mut cx);
    let held = cursor(&shell, &mut cx);
    eprintln!(
        "GH265 OBSERVED cursor_after_up_while_pending={held} editing={:?}",
        editing(&shell, &mut cx).is_some()
    );
    // S2-4, v0.3.12 RenameField.qml: Escape cannot abandon the write that is out, so the editor stays and Up moves nothing.
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    assert!(
        editing(&shell, &mut cx).is_some(),
        "Escape keeps the pending editor"
    );
    cx.simulate_keystrokes("up");
    draw(&mut cx);
    let moved = cursor(&shell, &mut cx);
    eprintln!("GH265 OBSERVED cursor_after_escape_up_while_pending={moved}");
    assert_eq!(moved, held, "the editor holds the keys until the reply");
    let before = lists(&shell, &mut cx);
    receive(
        &shell,
        &mut cx,
        BackendEvent::Producer(r#"{"t":"renamed","ok":true,"path":"/files/draft.txt"}"#.into()),
    );
    assert_eq!(
        lists(&shell, &mut cx),
        before + 1,
        "the folder is read again"
    );
    // The re-read is unanswered: Down is held under the re-read and lands once the listing does.
    let at = cursor(&shell, &mut cx);
    assert!(
        shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.busy()),
        "the re-read is out"
    );
    cx.simulate_keystrokes("down");
    draw(&mut cx);
    assert_eq!(
        cursor(&shell, &mut cx),
        at,
        "the held rows do not move under the re-read"
    );
    let queued = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().input.queued.is_some()
        })
    };
    assert!(
        queued(&shell, &mut cx),
        "Down is held for the re-read, not dropped"
    );
    land_on(&shell, &mut cx, 0, "/files", reread(), 4, 2);
    assert!(!queued(&shell, &mut cx), "the landing spends the held key");
    // The re-read keeps the renamed file on row 2 with a row below it, so the held Down shows it moved one row.
    assert_eq!(
        (at, cursor(&shell, &mut cx)),
        (2, 3),
        "the held Down moves one row past the renamed file"
    );
    close(&shell, &mut cx);
}

fn reread() -> Vec<flea::protocol::RowFacts> {
    vec![
        row("alpha", true),
        row("beta", true),
        row("draft.txt", false),
        row("zeta.txt", false),
    ]
}
