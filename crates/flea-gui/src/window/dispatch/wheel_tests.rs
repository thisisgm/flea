use super::test_shell::{land, open_root, row, sent, set_cursor, status};
use crate::{
    backend::Event as BackendEvent,
    g2::action_wheel::{
        geometry::{angle_for, point_at, INNER, OUTER},
        model::Mode,
    },
    state::Shell,
};
use gpui::{point, px, Modifiers, MouseButton, MouseDownEvent, TestAppContext, VisualTestContext};

fn alt_right_at(cx: &mut VisualTestContext, x: f32, y: f32) {
    cx.simulate_event(MouseDownEvent {
        position: point(px(x), px(y)),
        modifiers: Modifiers::alt(),
        button: MouseButton::Right,
        click_count: 1,
        first_mouse: false,
    });
    cx.run_until_parked();
}

#[gpui::test]
fn empty_listing_refuses_action_wheel_and_leaves_overlay_unmounted(cx: &mut TestAppContext) {
    let (shell, cx) = open_root(cx, "default");
    land(&shell, cx, "/files", Vec::new(), 1);
    cx.simulate_keystrokes("shift-w->W");
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        assert!(shell.action_wheel.is_none());
    });
    assert!(status(&shell, cx).contains("cursor"));
}

#[gpui::test]
fn keyboard_wheel_modal_flow_and_format_conversion_dispatch(cx: &mut TestAppContext) {
    let (shell, cx) = open_root(cx, "default");
    land(
        &shell,
        cx,
        "/files",
        vec![
            row("photo.jpg", false),
            row("clip.mp4", false),
            row("folder", true),
        ],
        1,
    );
    let _ = sent();

    // W opens the wheel on row 0 (photo.jpg), centered with Convert available (7 petals).
    cx.simulate_keystrokes("shift-w->W");
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let w = shell.action_wheel.as_ref().expect("wheel mounted");
        assert!(w.opened);
        assert_eq!(w.mode, Some(Mode::Actions));
        assert_eq!(w.items.len(), 7);
        assert!(w.is_dense());
    });

    // Stepped navigation wraps and does not leak to listing cursor.
    cx.simulate_keystrokes("left");
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let w = shell.action_wheel.as_ref().unwrap();
        assert_eq!(w.highlighted, Some(6));
        assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, 0);
    });

    // 'c' toggles into Convert mode, Escape steps back, second Escape closes.
    cx.simulate_keystrokes("c");
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let w = shell.action_wheel.as_ref().unwrap();
        assert_eq!(w.mode, Some(Mode::Convert));
        assert_eq!(w.items.len(), 7);
        assert_eq!(w.items[0].format, Some("png"));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let w = shell.action_wheel.as_ref().unwrap();
        assert!(w.opened);
        assert_eq!(w.mode, Some(Mode::Actions));
    });

    // Tab enters Convert mode; Enter lights first petal, second Enter dispatches convertbatch.
    cx.simulate_keystrokes("tab enter enter");
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        assert!(!shell.action_wheel_opened());
        assert_eq!(shell.wheel_converts.len(), 1);
    });
    let ops = sent();
    assert!(ops.iter().any(|l| l.contains(r#""c":"convertbatch""#)
        && l.contains(r#""format":"png""#)
        && l.contains(r#""/files/photo.jpg""#)));

    // Simulate convertdone ok:true clearing wheel_convert.
    let req = shell.read_with(cx, |s, _| s.wheel_converts[0].request_id);
    cx.update(|window, cx| {
        shell.update(cx, |s: &mut Shell, cx| {
            let line = format!(
                r#"{{"t":"convertdone","id":9,"requestId":{req},"ok":true,"path":"/files/photo (converted).png"}}"#
            );
            s.receive(0, BackendEvent::Operations(line), window, cx);
        });
    });
    cx.run_until_parked();
    shell.read_with(cx, |s, _| assert!(s.wheel_converts.is_empty()));
}

#[gpui::test]
fn directory_and_multiselect_hide_convert_petal_and_alt_right_click_preserves_selection(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = open_root(cx, "default");
    land(
        &shell,
        cx,
        "/files",
        vec![
            row("a.jpg", false),
            row("b.mp3", false),
            row("folder", true),
        ],
        1,
    );

    // Cursor on directory hides Convert (6 petals).
    set_cursor(&shell, cx, 2);
    cx.simulate_keystrokes("shift-w->W");
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let w = shell.action_wheel.as_ref().unwrap();
        assert_eq!(w.items.len(), 6);
        assert!(!w.items.iter().any(|i| i.id == "convert"));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    // Multi-select hides Convert and Alt+Right inside selection keeps it whole.
    let (x0, y0) = shell.read_with(cx, |s, _| {
        let frame = s.panes[0].as_ref().unwrap().input.drawn.unwrap().frame;
        (
            f32::from(frame.bounds.left()) + frame.cell_origin.0 + 40.0,
            f32::from(frame.bounds.top()) + frame.cell_origin.1 + frame.row * 0.5 - frame.scroll,
        )
    });
    cx.update(|_, cx| {
        shell.update(cx, |s, _| {
            let host = s.panes[0].as_mut().unwrap();
            host.selected = vec![0, 1];
            host.pane.cursor = 0;
        });
    });
    alt_right_at(cx, x0, y0);
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.panes[0].as_ref().unwrap().selected, vec![0, 1]);
        let w = shell.action_wheel.as_ref().unwrap();
        assert!(w.opened);
        assert_eq!(w.items.len(), 6);
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    // Alt+Right on row 0 after dropping selection opens 7-petal wheel; clicking Convert enters convert.
    cx.update(|_, cx| {
        shell.update(cx, |s, _| s.panes[0].as_mut().unwrap().selected.clear());
    });
    alt_right_at(cx, x0, y0);
    let convert_pt = shell.read_with(cx, |s, _| {
        let w = s.action_wheel.as_ref().unwrap();
        let idx = w.items.iter().position(|i| i.id == "convert").unwrap();
        let (dx, dy) = point_at((INNER + OUTER) * 0.5, angle_for(idx, w.items.len()));
        (w.center.0 + dx, w.center.1 + dy)
    });
    cx.simulate_mouse_down(
        point(px(convert_pt.0), px(convert_pt.1)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.run_until_parked();
    shell.read_with(cx, |s, _| {
        let w = s.action_wheel.as_ref().unwrap();
        assert!(w.opened);
        assert_eq!(w.mode, Some(Mode::Convert));
    });
}

#[gpui::test]
fn concurrent_wheel_conversions_track_multiple_requests_independently(cx: &mut TestAppContext) {
    let (shell, cx) = open_root(cx, "default");
    land(
        &shell,
        cx,
        "/files",
        vec![row("photo.jpg", false), row("clip.mp4", false)],
        1,
    );
    let _ = sent();

    cx.simulate_keystrokes("shift-w->W tab enter enter");
    cx.run_until_parked();
    set_cursor(&shell, cx, 1);
    cx.simulate_keystrokes("shift-w->W tab enter enter");
    cx.run_until_parked();

    let (first_id, second_id) = shell.read_with(cx, |s, _| {
        assert_eq!(s.wheel_converts.len(), 2);
        (
            s.wheel_converts[0].request_id,
            s.wheel_converts[1].request_id,
        )
    });
    assert_ne!(first_id, second_id);

    // Completing the second conversion leaves the first conversion in flight.
    cx.update(|window, cx| {
        shell.update(cx, |s: &mut Shell, cx| {
            let line = format!(
                r#"{{"t":"convertdone","id":22,"requestId":{second_id},"ok":true,"path":"/files/clip (converted).mov"}}"#
            );
            s.receive(0, BackendEvent::Operations(line), window, cx);
        });
    });
    cx.run_until_parked();
    shell.read_with(cx, |s, _| {
        assert_eq!(s.wheel_converts.len(), 1);
        assert_eq!(s.wheel_converts[0].request_id, first_id);
    });

    cx.update(|window, cx| {
        shell.update(cx, |s: &mut Shell, cx| {
            let line = format!(
                r#"{{"t":"convertdone","id":21,"requestId":{first_id},"ok":true,"path":"/files/photo (converted).png"}}"#
            );
            s.receive(0, BackendEvent::Operations(line), window, cx);
        });
    });
    cx.run_until_parked();
    shell.read_with(cx, |s, _| assert!(s.wheel_converts.is_empty()));
}

#[path = "wheel_snapshot_tests.rs"]
mod snapshot_tests;
