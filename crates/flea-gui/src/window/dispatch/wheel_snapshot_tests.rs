use super::super::test_shell::{land, open_root, row, sent, status};
use crate::{backend::Event as BackendEvent, state::Shell};
use gpui::TestAppContext;

#[gpui::test]
fn multi_window_selection_resolves_off_window_paths_through_snapshot_validate(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = open_root(cx, "default");
    land(
        &shell,
        cx,
        "/files",
        vec![row("a.jpg", false), row("b.jpg", false)],
        1,
    );
    cx.update(|_, cx| {
        shell.update(cx, |s, _| {
            // Row 800 lies outside host.pane.held and must be resolved via snapshot/validate.
            let host = s.panes[0].as_mut().unwrap();
            host.selected = vec![0, 800];
            host.pane.cursor = 0;
        });
    });
    let _ = sent();

    cx.simulate_keystrokes("shift-w->W");
    cx.run_until_parked();
    let snap_id = shell.read_with(cx, |s, _| {
        let w = s.action_wheel.as_ref().unwrap();
        w.capture.as_ref().unwrap().id
    });
    let ops = sent();
    assert!(
        ops.iter()
            .any(|l| l.contains(r#""op":"snapshot""#) && l.contains(r#""rows":[0,800]"#)),
        "expected snapshot with full selection rows: {ops:?}"
    );

    // Choose Compress (index 4 when Convert is hidden on multi-select) before snapshot returns.
    let compress_idx = shell.read_with(cx, |s, _| {
        s.action_wheel
            .as_ref()
            .unwrap()
            .items
            .iter()
            .position(|i| i.id == "compress")
            .unwrap()
    });
    for _ in 0..=compress_idx {
        cx.simulate_keystrokes("right");
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        sent().iter().all(|l| !l.contains(r#""c":"archive""#)),
        "must not drop off-window row 800 before backend snapshot resolves"
    );

    // Deliver snapshot, then backend validate returning both paths across scroll windows.
    cx.update(|window, cx| {
        shell.update(cx, |s: &mut Shell, cx| {
            let line = format!(
                r#"{{"t":"menuaction","op":"snapshot","id":{snap_id},"ok":true,"count":2,"kinds":[32768,32768],"modes":[420,420],"names":["/files/a.jpg","/files/z800.mp4"]}}"#
            );
            s.receive(0, BackendEvent::Producer(line), window, cx);
        });
    });
    cx.run_until_parked();
    assert!(sent()
        .iter()
        .any(|l| l.contains(r#""op":"validate""#) && l.contains(r#""action":"compress:zip""#)));

    cx.update(|window, cx| {
        shell.update(cx, |s: &mut Shell, cx| {
            let line = format!(
                r#"{{"t":"menuaction","op":"validate","id":{snap_id},"ok":true,"action":"compress:zip","paths":["/files/a.jpg","/files/z800.mp4"]}}"#
            );
            s.receive(0, BackendEvent::Producer(line), window, cx);
        });
    });
    cx.run_until_parked();

    let after = sent();
    assert!(
        after.iter().any(|l| l.contains(r#""c":"archive""#)
            && l.contains("/files/a.jpg")
            && l.contains("/files/z800.mp4")),
        "expected compress archive to include both validated paths: {after:?}"
    );
    shell.read_with(cx, |s, _| {
        assert!(!s.panes[0].as_ref().unwrap().nav.gate.wheel_open);
    });
}

#[gpui::test]
fn watch_gate_holds_while_wheel_open_and_refuses_deleted_target(cx: &mut TestAppContext) {
    let (shell, cx) = open_root(cx, "default");
    land(&shell, cx, "/files", vec![row("photo.jpg", false)], 1);
    let _ = sent();

    cx.simulate_keystrokes("shift-w->W");
    cx.run_until_parked();
    let snap_id = shell.read_with(cx, |s, _| {
        let host = s.panes[0].as_ref().unwrap();
        assert!(host.nav.gate.wheel_open);
        assert!(host.nav.gate.owned());
        s.action_wheel
            .as_ref()
            .unwrap()
            .capture
            .as_ref()
            .unwrap()
            .id
    });

    // Simulate background watch change notification while wheel is open; gate must keep rows locked.
    cx.update(|window, cx| {
        shell.update(cx, |s: &mut Shell, cx| {
            let host = s.panes[0].as_mut().unwrap();
            let now = host.pane.now();
            host.nav.watch.changed("/files", "/files", now);
            s.run_navigation(0, window, cx);
        });
    });
    cx.run_until_parked();
    shell.read_with(cx, |s, _| {
        assert!(s.panes[0].as_ref().unwrap().nav.watch.stale);
    });

    // Backend reports target disappeared on disk when Shelf is validated.
    cx.update(|window, cx| {
        shell.update(cx, |s: &mut Shell, cx| {
            let line = format!(
                r#"{{"t":"menuaction","op":"snapshot","id":{snap_id},"ok":true,"count":1,"kinds":[32768],"modes":[420],"names":["/files/photo.jpg"]}}"#
            );
            s.receive(0, BackendEvent::Producer(line), window, cx);
        });
    });
    let shelf_idx = shell.read_with(cx, |s, _| {
        s.action_wheel
            .as_ref()
            .unwrap()
            .items
            .iter()
            .position(|i| i.id == "shelf")
            .unwrap()
    });
    for _ in 0..=shelf_idx {
        cx.simulate_keystrokes("right");
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    cx.update(|window, cx| {
        shell.update(cx, |s: &mut Shell, cx| {
            let line = format!(
                r#"{{"t":"menuaction","op":"validate","id":{snap_id},"ok":false,"error":"photo.jpg: item not found"}}"#
            );
            s.receive(0, BackendEvent::Producer(line), window, cx);
        });
    });
    cx.run_until_parked();

    assert!(status(&shell, cx).contains("photo.jpg: item not found"));
    shell.read_with(cx, |s, _| {
        let host = s.panes[0].as_ref().unwrap();
        assert!(!host.nav.gate.wheel_open);
        assert!(s.action_wheel.as_ref().is_none_or(|w| !w.opened));
    });
}
