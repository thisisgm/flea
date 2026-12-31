//! Regression test for idle cleanup of departed text-only external drags with outside pointer (#1132).
use super::external_finish_tests::{assert_no_writes, open_followed};
use super::mounted_tests::{centre, frame, Root};
use super::router::{self, Native};
use crate::list::bench;
use flea::ui_logic_drag_drop::PLAIN;
use gpui::{
    AppContext, FileDropEvent, InputEvent, Modifiers, MouseExitEvent, NativeDragAction,
    PlatformInput,
};
use std::sync::Arc;

#[test]
fn departed_text_only_hover_with_outside_pointer_clears_on_idle_frame() {
    let root = Root::new("ext-idle-text-hover");
    let mut cx = bench::real_cx();
    let (handle, mut lines) = open_followed(&mut cx, &root);
    let pos = centre(&mut cx, handle, 0);

    cx.update_window(handle.into(), |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseExited(MouseExitEvent {
                position: pos,
                pressed_button: None,
                modifiers: Modifiers::none(),
            }),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();

    let types = vec![PLAIN.to_owned()];
    let get = |mime: &str| match mime {
        PLAIN => Some(Arc::<[u8]>::from(b"plain text from another app".as_slice())),
        _ => None,
    };
    handle
        .update(&mut cx, |_, window, cx| {
            let key = window.window_handle().window_id().as_u64();
            let native = Native::new(
                key,
                (f32::from(pos.x), f32::from(pos.y)),
                false,
                &types,
                &get,
                Some(NativeDragAction::Copy),
                false,
                false,
            );
            assert!(router::shared(cx).land(&native));
            assert!(super::join::hovered(key, cx), "text offer cached in hover");
            assert!(!cx.has_active_drag(), "no active drag for text-only offer");
        })
        .unwrap();

    cx.update_window(handle.into(), |_, window, cx| {
        window.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    frame(&mut cx, handle);

    handle
        .update(&mut cx, |_, window, cx| {
            let key = window.window_handle().window_id().as_u64();
            assert!(!cx.has_active_drag(), "still no active drag after exit");
            assert!(
                !super::join::hovered(key, cx),
                "departed text-only hover cleared on idle frame"
            );
        })
        .unwrap();
    assert_no_writes(&mut lines);
}
