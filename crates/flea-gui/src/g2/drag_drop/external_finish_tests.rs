//! Regression tests for Wayland external drag post-drop finishing, timeout, and replacement drags (#1132).
use super::files::{Files, Holding};
use super::mounted_tests::{centre, drain, frame, open, Root};
use super::router::{self, Client};
use crate::{list::bench, state::Shell};
use gpui::{
    point, px, ExternalDragPayload, FileDropEvent, InputEvent, Modifiers, MouseButton,
    NativeDragAction, NativeDragEvent, NativeDragPayload, NativeDragPhase, Pixels, Point,
    VisualTestContext, WindowHandle,
};
use std::cell::RefCell;
use std::rc::Rc;

const PAST_DRAG_THRESHOLD: f32 = 12.;

fn start_external_lift(
    vcx: &mut VisualTestContext,
    handle: WindowHandle<Shell>,
    from: Point<Pixels>,
    expected_offers: usize,
) -> NativeDragPayload {
    vcx.simulate_mouse_move(from, None, Modifiers::default());
    vcx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(
        point(from.x + px(PAST_DRAG_THRESHOLD), from.y),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    vcx.run_until_parked();
    let payloads = vcx
        .platform()
        .window(handle.into())
        .unwrap()
        .external_drag_payloads();
    assert_eq!(payloads.len(), expected_offers);
    let ExternalDragPayload::Mime(payload) = payloads.last().unwrap().clone() else {
        panic!("expected Mime external drag payload");
    };
    handle
        .update(vcx, |shell, window, cx| {
            assert!(cx.has_active_drag(), "drag starts active in window");
            assert_eq!(
                shell.file_drag_lift(window, cx).map(|lift| lift.serial),
                Some(payload.source_id),
            );
        })
        .unwrap();
    payload
}

fn status_lines(vcx: &mut VisualTestContext, handle: WindowHandle<Shell>) -> Vec<String> {
    handle
        .update(vcx, |shell, _, cx| {
            shell.status_messages(cx, |messages, _| {
                messages
                    .activities()
                    .iter()
                    .map(|entry| entry.text.clone())
                    .collect()
            })
        })
        .unwrap()
}

fn drop_on_external_app(vcx: &mut VisualTestContext, source_id: u64) {
    vcx.update(|window, cx| {
        window.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
        router::shared(cx).source(&NativeDragEvent {
            source_id,
            action: Some(NativeDragAction::Copy),
            phase: NativeDragPhase::Dropped,
        });
        window.dispatch_event(FileDropEvent::Ended.to_platform_input(), cx);
    });
    vcx.run_until_parked();
}

#[test]
fn files_source_dropped_clears_handed_and_late_cancel_ignores_replacement_serial() {
    let (send, _receive) = async_channel::unbounded();
    let (ended_tx, ended_rx) = async_channel::unbounded();
    let held = Rc::new(RefCell::new(Some(Holding {
        tag: "proc#1".into(),
        serial: 1,
        handed: true,
    })));
    let files = Files {
        window: 4,
        send,
        held: held.clone(),
        hover: Rc::default(),
        ended: Some(ended_tx),
    };

    files.source(&NativeDragEvent {
        source_id: 1,
        action: Some(NativeDragAction::Copy),
        phase: NativeDragPhase::Dropped,
    });
    assert!(
        held.borrow().as_ref().is_some_and(|lift| !lift.handed),
        "Dropped clears handed without retiring held prematurely"
    );
    assert!(
        ended_rx.try_recv().is_err(),
        "Dropped must not emit ended before Finished or Cancelled"
    );

    *held.borrow_mut() = Some(Holding {
        tag: "proc#2".into(),
        serial: 2,
        handed: false,
    });

    files.source(&NativeDragEvent {
        source_id: 1,
        action: Some(NativeDragAction::Copy),
        phase: NativeDragPhase::Cancelled,
    });
    assert_eq!(
        held.borrow().as_ref().map(|lift| lift.serial),
        Some(2),
        "late Cancelled for old source_id must not clear replacement lift"
    );
    assert!(
        ended_rx.try_recv().is_err(),
        "late Cancelled for old source_id must not dispatch settle_row_drag"
    );
}

#[test]
fn external_drop_then_replacement_drag_keeps_second_lift_on_late_cancel() {
    let root = Root::new("ext-replace");
    let mut cx = bench::real_cx();
    let (handle, mut lines) = open(&mut cx, root.src());
    handle
        .update(&mut cx, |shell, window, cx| {
            shell.follow_file_drags(window, cx)
        })
        .unwrap();
    frame(&mut cx, handle);
    cx.platform()
        .window(handle.into())
        .unwrap()
        .set_start_external_drag_result(true);
    let file = centre(&mut cx, handle, 1);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);

    let drag1 = start_external_lift(&mut vcx, handle, file, 1);
    drop_on_external_app(&mut vcx, drag1.source_id);
    assert!(
        !vcx.update(|_, cx| cx.has_active_drag()),
        "FileDropEvent::Ended releases active drag immediately on external drop"
    );

    let drag2 = start_external_lift(&mut vcx, handle, file, 2);
    assert_ne!(drag2.source_id, drag1.source_id);
    assert!(
        !status_lines(&mut vcx, handle).is_empty(),
        "replacement drag shows its status-bar cue"
    );

    vcx.update(|_, cx| {
        router::shared(cx).source(&NativeDragEvent {
            source_id: drag1.source_id,
            action: Some(NativeDragAction::Copy),
            phase: NativeDragPhase::Cancelled,
        });
    });
    vcx.run_until_parked();

    handle
        .update(&mut vcx, |shell, window, cx| {
            assert_eq!(
                shell.file_drag_lift(window, cx).map(|lift| lift.serial),
                Some(drag2.source_id),
                "late Cancelled for drag 1 must leave drag 2 lift intact"
            );
            assert!(cx.has_active_drag(), "drag 2 stays active");
        })
        .unwrap();
    assert!(
        !status_lines(&mut vcx, handle).is_empty(),
        "late Cancelled for drag 1 must keep drag 2 status-bar cue"
    );
    assert!(drain(&mut lines)
        .iter()
        .all(|line| !line.contains("transfer") && !line.contains("collisions")));
}

#[test]
fn external_drop_retired_by_finish_timeout_clears_lift_and_status_cue() {
    let root = Root::new("ext-timeout");
    let mut cx = bench::real_cx();
    let (handle, mut lines) = open(&mut cx, root.src());
    handle
        .update(&mut cx, |shell, window, cx| {
            shell.follow_file_drags(window, cx)
        })
        .unwrap();
    frame(&mut cx, handle);
    cx.platform()
        .window(handle.into())
        .unwrap()
        .set_start_external_drag_result(true);
    let file = centre(&mut cx, handle, 1);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);

    let drag1 = start_external_lift(&mut vcx, handle, file, 1);
    drop_on_external_app(&mut vcx, drag1.source_id);

    vcx.update(|_, cx| {
        router::shared(cx).source(&NativeDragEvent {
            source_id: drag1.source_id,
            action: Some(NativeDragAction::Copy),
            phase: NativeDragPhase::Cancelled,
        });
    });
    vcx.run_until_parked();

    handle
        .update(&mut vcx, |shell, window, cx| {
            assert!(
                shell.file_drag_lift(window, cx).is_none(),
                "finish-timer Cancelled clears Drags lift via settle_row_drag"
            );
            assert!(!cx.has_active_drag());
        })
        .unwrap();
    assert!(
        status_lines(&mut vcx, handle).is_empty(),
        "finish-timer Cancelled clears the drag status-bar cue"
    );
    frame(&mut cx, handle);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    assert!(status_lines(&mut vcx, handle).is_empty());
    assert!(drain(&mut lines)
        .iter()
        .all(|line| !line.contains("transfer") && !line.contains("collisions")));
}
