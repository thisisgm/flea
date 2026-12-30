use super::*;

#[gpui::test]
fn mtp_reload_waiting_footer_persists_and_clears_with_automatic_recovery(cx: &mut TestAppContext) {
    let (shell, mut cx) = pending(cx);
    let footer = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            let footer = shell.surfaces[0].footer.as_ref().unwrap().read(cx);
            let drawn = footer.line.read(cx).drawn();
            (
                drawn.primary.to_string(),
                drawn.error,
                drawn.hint.to_string(),
            )
        })
    };
    let expected = (
        "That folder is not responding.".to_owned(),
        true,
        String::new(),
    );
    assert_eq!(footer(&mut cx), expected);
    cx.advance_clock(Duration::from_secs(12));
    cx.run_until_parked();
    draw(&mut cx);
    assert_eq!(
        footer(&mut cx),
        expected,
        "the state outlives an ordinary error notice"
    );
    land(
        &shell,
        &mut cx,
        "/files/phone",
        vec![row("automatic.jpg", false)],
        2,
    );
    assert_ne!(footer(&mut cx).0, expected.0);
    assert!(!footer(&mut cx).1);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn mtp_reload_dual_tab_ring_targets_each_pending_pane(cx: &mut TestAppContext) {
    use super::super::{land_on, open_with};
    let (shell, mut cx) = open_with(cx, r#""keys":"default","view":"dual""#, None);
    for side in 0..2 {
        land_on(
            &shell,
            &mut cx,
            side,
            "/files",
            vec![row("phone", true)],
            1,
            1,
        );
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                let _ = shell.step(
                    side,
                    crate::window::navigate::Step::Open(format!("/phone-{side}")),
                    window,
                    cx,
                );
            })
        });
    }
    wait(&mut cx);
    for (keys, expected) in [
        ("tab", "reload-left"),
        ("tab", "list"),
        ("tab", "reload-right"),
        ("shift-tab", "list"),
        ("shift-tab", "reload-left"),
    ] {
        cx.simulate_keystrokes(keys);
        assert_eq!(
            cx.update(|window, cx| shell.read(cx).focus_view(window, cx)),
            expected
        );
    }
    cx.simulate_keystrokes("tab tab");
    assert_eq!(focus(&shell, &mut cx), "reload-right");
    let right = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            shell.panes[1].as_ref().unwrap().nav.counters.lists
        })
    };
    let before = right(&mut cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        right(&mut cx),
        before + 1,
        "Enter on the right control retries the right pane"
    );
    assert_eq!(asked_on(&shell, &mut cx, 1), "/phone-1");
    assert!(shell.read_with(&cx, |shell, _| !shell.panes[1].as_ref().unwrap().waiting));
    assert!(shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().waiting));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
