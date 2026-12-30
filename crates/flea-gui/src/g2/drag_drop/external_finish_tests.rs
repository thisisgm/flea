//! Regression tests for Wayland external drag post-drop finishing, timeout, and replacement drags (#1132).
use super::files::{Files, Holding};
use super::mounted_tests::{centre, drain, frame, open, Root};
use super::router::{self, Client, Native};
use crate::{list::bench, state::Shell};
use flea::ui_logic_drag_drop::{Marker, ROWS_MIME, URILIST};
use gpui::{
    point, px, AppContext, ExternalDragPayload, ExternalPaths, FileDropEvent, InputEvent,
    Modifiers, MouseButton, NativeDragAction, NativeDragEvent, NativeDragPayload, NativeDragPhase,
    Pixels, Point, TestAppContext, VisualTestContext, WindowHandle,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

const PAST_DRAG_THRESHOLD: f32 = 12.;
const DRAG_LINE: u64 = 1 << 33;
const HELD_LINE: &str = "Move 1 item to a folder \u{00b7} ctrl copies, shift moves";
const ALPHA_LINE: &str = "Move 1 item to alpha \u{00b7} ctrl copies, shift moves";

pub(super) fn open_followed(
    cx: &mut TestAppContext,
    root: &Root,
) -> (WindowHandle<Shell>, impl FnMut() -> Option<String> + use<>) {
    let (handle, lines) = open(cx, root.src());
    handle
        .update(cx, |shell, window, cx| shell.follow_file_drags(window, cx))
        .unwrap();
    frame(cx, handle);
    cx.platform()
        .window(handle.into())
        .unwrap()
        .set_start_external_drag_result(true);
    (handle, lines)
}

fn start_external_lift(
    vcx: &mut VisualTestContext,
    handle: WindowHandle<Shell>,
    from: Point<Pixels>,
    expected_offers: usize,
) -> NativeDragPayload {
    vcx.simulate_mouse_move(from, None, Modifiers::default());
    vcx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    let moved = point(from.x + px(PAST_DRAG_THRESHOLD), from.y);
    vcx.simulate_mouse_move(moved, Some(MouseButton::Left), Modifiers::default());
    vcx.run_until_parked();
    let window = vcx.platform().window(handle.into()).unwrap();
    let payloads = window.external_drag_payloads();
    assert_eq!(payloads.len(), expected_offers);
    let ExternalDragPayload::Mime(payload) = payloads.last().unwrap().clone() else {
        panic!("expected Mime external drag payload");
    };
    handle
        .update(vcx, |shell, window, cx| {
            assert!(cx.has_active_drag(), "drag starts active in window");
            let serial = shell.file_drag_lift(window, cx).map(|lift| lift.serial);
            assert_eq!(serial, Some(payload.source_id));
        })
        .unwrap();
    payload
}

fn drag_line(vcx: &mut VisualTestContext, handle: WindowHandle<Shell>) -> Option<String> {
    handle
        .update(vcx, |shell, _, cx| {
            shell.status_messages(cx, |messages, _| {
                messages
                    .activities()
                    .iter()
                    .find(|entry| entry.owner == DRAG_LINE)
                    .map(|entry| entry.text.clone())
            })
        })
        .unwrap()
}

fn send_source(vcx: &mut VisualTestContext, source_id: u64, phase: NativeDragPhase) {
    vcx.update(|_, cx| {
        router::shared(cx).source(&NativeDragEvent {
            source_id,
            action: Some(NativeDragAction::Copy),
            phase,
        });
    });
    vcx.run_until_parked();
}

fn drop_on_external_app(vcx: &mut VisualTestContext, source_id: u64, ended_first: bool) {
    vcx.update(|window, cx| {
        window.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
        let dropped = NativeDragEvent {
            source_id,
            action: Some(NativeDragAction::Copy),
            phase: NativeDragPhase::Dropped,
        };
        if ended_first {
            window.dispatch_event(FileDropEvent::Ended.to_platform_input(), cx);
            router::shared(cx).source(&dropped);
        } else {
            router::shared(cx).source(&dropped);
            window.dispatch_event(FileDropEvent::Ended.to_platform_input(), cx);
        }
    });
    vcx.run_until_parked();
}

fn hover_incoming_over_row0(
    cx: &mut TestAppContext,
    handle: WindowHandle<Shell>,
    root: &Root,
    to: Point<Pixels>,
) {
    let source = format!("{}/b.txt", root.src());
    let marker = Marker {
        instance: "another-process".into(),
        source: root.src(),
        rows: vec![1],
        shift: true,
        deletable: true,
        copy: false,
        dev: 0,
        listing: 2,
    }
    .encode();
    let uris = flea::ui_logic_file_clipboard::build_urilist(std::slice::from_ref(&source));
    let types = vec![ROWS_MIME.to_owned(), URILIST.to_owned()];
    let get = |mime: &str| match mime {
        ROWS_MIME => Some(Arc::<[u8]>::from(marker.as_bytes())),
        URILIST => Some(Arc::<[u8]>::from(uris.as_slice())),
        _ => None,
    };
    handle
        .update(cx, |_, window, cx| {
            let key = window.window_handle().window_id().as_u64();
            let pos = (f32::from(to.x), f32::from(to.y));
            let native = Native::new(
                key,
                pos,
                false,
                &types,
                &get,
                Some(NativeDragAction::Move),
                false,
                true,
            );
            assert!(router::shared(cx).land(&native));
        })
        .unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        let paths = ExternalPaths([std::path::PathBuf::from(&source)].into_iter().collect());
        let entered = FileDropEvent::Entered {
            position: to,
            paths,
        };
        window.dispatch_event(entered.to_platform_input(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    frame(cx, handle);
}

fn assert_incoming_active(
    vcx: &mut VisualTestContext,
    handle: WindowHandle<Shell>,
    expect_no_lift: bool,
    context: &str,
) {
    handle
        .update(vcx, |shell, window, cx| {
            let key = window.window_handle().window_id().as_u64();
            if expect_no_lift {
                assert!(shell.file_drag_lift(window, cx).is_none(), "{context}");
            }
            assert!(cx.has_active_drag(), "{context}: active drag");
            assert!(super::join::hovered(key, cx), "{context}: hover cached");
            let states = shell.list_states(0, window, cx);
            assert_eq!(states.drop_target, Some(0), "{context}: row 0 lit");
            assert_eq!(states.drop_label.as_deref(), Some("move here"), "{context}");
        })
        .unwrap();
    assert_eq!(
        drag_line(vcx, handle).as_deref(),
        Some(ALPHA_LINE),
        "{context}"
    );
}

fn exit_incoming_and_assert_clean(cx: &mut TestAppContext, handle: WindowHandle<Shell>) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    frame(cx, handle);
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    handle
        .update(&mut vcx, |shell, window, cx| {
            let key = window.window_handle().window_id().as_u64();
            assert!(!cx.has_active_drag());
            assert!(!super::join::hovered(key, cx));
            let states = shell.list_states(0, window, cx);
            assert_eq!((states.drop_target, states.drop_label), (None, None));
        })
        .unwrap();
    assert_eq!(drag_line(&mut vcx, handle), None);
}

pub(super) fn assert_no_writes(lines: &mut impl FnMut() -> Option<String>) {
    assert!(drain(lines)
        .iter()
        .all(|line| !line.contains("transfer") && !line.contains("collisions")));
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
    let event = |phase| NativeDragEvent {
        source_id: 1,
        action: Some(NativeDragAction::Copy),
        phase,
    };
    files.source(&event(NativeDragPhase::Dropped));
    assert!(held.borrow().as_ref().is_some_and(|lift| !lift.handed));
    assert!(ended_rx.try_recv().is_err());

    *held.borrow_mut() = Some(Holding {
        tag: "proc#2".into(),
        serial: 2,
        handed: false,
    });
    files.source(&event(NativeDragPhase::Cancelled));
    assert_eq!(held.borrow().as_ref().map(|lift| lift.serial), Some(2));
    assert!(ended_rx.try_recv().is_err());
}

#[test]
fn ended_alone_clears_restored_active_drag_before_dropped() {
    let root = Root::new("ext-ended-alone");
    let mut cx = bench::real_cx();
    let (handle, mut lines) = open_followed(&mut cx, &root);
    let file = centre(&mut cx, handle, 1);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);

    let drag1 = start_external_lift(&mut vcx, handle, file, 1);
    let paths = ExternalPaths(
        [format!("{}/b.txt", root.src()).into()]
            .into_iter()
            .collect(),
    );
    vcx.update(|window, cx| {
        window.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
        let reenter = FileDropEvent::OwnDragEntered {
            position: file,
            paths,
        };
        window.dispatch_event(reenter.to_platform_input(), cx);
        assert!(cx.has_active_drag(), "restored drag is active before Ended");
        window.dispatch_event(FileDropEvent::Ended.to_platform_input(), cx);
        assert!(!cx.has_active_drag(), "Ended alone clears active drag");
    });
    send_source(&mut vcx, drag1.source_id, NativeDragPhase::Dropped);
    assert_no_writes(&mut lines);
}

#[test]
fn external_drop_then_replacement_drag_keeps_second_lift_on_late_cancel() {
    for ended_first in [true, false] {
        let root = Root::new("ext-replace");
        let mut cx = bench::real_cx();
        let (handle, mut lines) = open_followed(&mut cx, &root);
        let file = centre(&mut cx, handle, 1);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);

        let drag1 = start_external_lift(&mut vcx, handle, file, 1);
        drop_on_external_app(&mut vcx, drag1.source_id, ended_first);
        assert!(!vcx.update(|_, cx| cx.has_active_drag()));

        let drag2 = start_external_lift(&mut vcx, handle, file, 2);
        assert_ne!(drag2.source_id, drag1.source_id);
        assert_eq!(drag_line(&mut vcx, handle).as_deref(), Some(HELD_LINE));

        send_source(&mut vcx, drag1.source_id, NativeDragPhase::Cancelled);
        handle
            .update(&mut vcx, |shell, window, cx| {
                let serial = shell.file_drag_lift(window, cx).map(|lift| lift.serial);
                assert_eq!(serial, Some(drag2.source_id));
                assert!(cx.has_active_drag());
            })
            .unwrap();
        assert_eq!(drag_line(&mut vcx, handle).as_deref(), Some(HELD_LINE));
        assert_no_writes(&mut lines);
    }
}

#[test]
fn external_drop_retired_by_finish_timeout_clears_lift_and_status_cue() {
    let root = Root::new("ext-timeout");
    let mut cx = bench::real_cx();
    let (handle, mut lines) = open_followed(&mut cx, &root);
    let file = centre(&mut cx, handle, 1);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);

    let drag1 = start_external_lift(&mut vcx, handle, file, 1);
    drop_on_external_app(&mut vcx, drag1.source_id, true);
    send_source(&mut vcx, drag1.source_id, NativeDragPhase::Cancelled);

    handle
        .update(&mut vcx, |shell, window, cx| {
            assert!(shell.file_drag_lift(window, cx).is_none());
            assert!(!cx.has_active_drag());
        })
        .unwrap();
    assert_eq!(drag_line(&mut vcx, handle), None);
    frame(&mut cx, handle);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    assert_eq!(drag_line(&mut vcx, handle), None);
    assert_no_writes(&mut lines);
}

#[test]
fn late_source_retirement_preserves_active_incoming_drag_in_same_window() {
    for phase in [NativeDragPhase::Cancelled, NativeDragPhase::Finished] {
        let root = Root::new("ext-overlap-same");
        let mut cx = bench::real_cx();
        let (handle, mut lines) = open_followed(&mut cx, &root);
        let file = centre(&mut cx, handle, 1);
        let folder = centre(&mut cx, handle, 0);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);

        let drag_a = start_external_lift(&mut vcx, handle, file, 1);
        drop_on_external_app(&mut vcx, drag_a.source_id, true);

        hover_incoming_over_row0(&mut cx, handle, &root, folder);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        assert_incoming_active(&mut vcx, handle, false, "before terminal event");

        send_source(&mut vcx, drag_a.source_id, phase);
        frame(&mut cx, handle);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        assert_incoming_active(&mut vcx, handle, true, "after A terminal event");

        exit_incoming_and_assert_clean(&mut cx, handle);
        assert_no_writes(&mut lines);
    }
}

#[test]
fn late_source_retirement_preserves_incoming_drag_in_second_window() {
    for phase in [NativeDragPhase::Cancelled, NativeDragPhase::Finished] {
        let root = Root::new("ext-overlap-xwin");
        let mut cx = bench::real_cx();
        let (win1, mut lines1) = open_followed(&mut cx, &root);
        let (win2, mut lines2) = open_followed(&mut cx, &root);
        let file1 = centre(&mut cx, win1, 1);
        let folder2 = centre(&mut cx, win2, 0);
        let mut vcx1 = VisualTestContext::from_window(win1.into(), &cx);

        let drag_a = start_external_lift(&mut vcx1, win1, file1, 1);
        drop_on_external_app(&mut vcx1, drag_a.source_id, true);

        hover_incoming_over_row0(&mut cx, win2, &root, folder2);
        let mut vcx2 = VisualTestContext::from_window(win2.into(), &cx);
        assert_incoming_active(&mut vcx2, win2, true, "win2 before A terminal event");

        send_source(&mut vcx1, drag_a.source_id, phase);
        frame(&mut cx, win1);
        frame(&mut cx, win2);
        let mut vcx1 = VisualTestContext::from_window(win1.into(), &cx);
        let mut vcx2 = VisualTestContext::from_window(win2.into(), &cx);
        win1.update(&mut vcx1, |shell, window, cx| {
            assert!(shell.file_drag_lift(window, cx).is_none());
        })
        .unwrap();
        assert_eq!(drag_line(&mut vcx1, win1), None);
        assert_incoming_active(&mut vcx2, win2, true, "win2 after A terminal event");

        exit_incoming_and_assert_clean(&mut cx, win2);
        assert_no_writes(&mut lines1);
        assert_no_writes(&mut lines2);
    }
}
