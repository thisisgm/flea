//! 500 ms OR 10 MiB Transfer Card gate and Cancel/Escape tests for LocalSend and Taildrop.
use super::*;
use crate::g2::file_ops::progress::{SEND_HOLD_MS, SEND_IMMEDIATE_BYTES};

fn send_job(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    id: u64,
    provider: &str,
    total_bytes: u64,
) {
    let payload = format!(
        r#"{{"t":"job","job":{{"id":{id},"kind":"send","provider":"{provider}","head":"Sending 1 of 1 to Laptop","file":"file.bin","done":0,"total":1,"bytes":0,"totalBytes":{total_bytes},"itemBytes":{total_bytes},"rate":0,"left":null,"state":"running","reason":"","output":[],"undo":false,"cancelled":false,"phase":"","check":"","receipt":"","note":"","target":"Laptop","at":1,"label":"Sending"}},"unfinished":1}}"#
    );
    line(cx, handle, &payload);
}

fn send_done(cx: &mut TestAppContext, handle: WindowHandle<Root>, id: u64, provider: &str) {
    let payload = format!(
        r#"{{"t":"job","job":{{"id":{id},"kind":"send","provider":"{provider}","head":"Sent","file":"file.bin","done":1,"total":1,"bytes":0,"totalBytes":0,"itemBytes":0,"rate":0,"left":null,"state":"done","reason":"","output":[],"undo":false,"cancelled":false,"phase":"","check":"","receipt":"","note":"","target":"Laptop","at":1,"label":"Sending"}},"unfinished":0}}"#
    );
    line(cx, handle, &payload);
}

#[gpui::test]
fn small_localsend_and_taildrop_stay_hidden_until_500_ms_then_draw(cx: &mut TestAppContext) {
    for provider in ["localsend", "taildrop"] {
        let (backend, _received) = Backend::test_operation_channel();
        let handle = open_with(cx, backend);
        send_job(cx, handle, 41, provider, SEND_IMMEDIATE_BYTES - 1);
        assert!(
            !drawn(cx, handle),
            "{provider}: small send must stay hidden at 0 ms"
        );
        advance(cx, handle, 150);
        assert!(
            !drawn(cx, handle),
            "{provider}: small send must stay hidden past 150 ms"
        );
        advance(cx, handle, SEND_HOLD_MS - 150 - 1);
        assert!(
            !drawn(cx, handle),
            "{provider}: small send must stay hidden at 499 ms"
        );
        advance(cx, handle, 1);
        assert!(
            drawn(cx, handle),
            "{provider}: small send must surface at 500 ms"
        );
    }
}

#[gpui::test]
fn fast_small_localsend_and_taildrop_finish_quietly_without_card(cx: &mut TestAppContext) {
    for provider in ["localsend", "taildrop"] {
        let (backend, _received) = Backend::test_operation_channel();
        let handle = open_with(cx, backend);
        send_job(cx, handle, 42, provider, 4096);
        assert!(!drawn(cx, handle), "{provider}: hidden at 0 ms");
        advance(cx, handle, SEND_HOLD_MS - 1);
        send_done(cx, handle, 42, provider);
        assert!(
            !drawn(cx, handle),
            "{provider}: finished before 500 ms never draws"
        );
        advance(cx, handle, 200);
        assert!(
            !drawn(cx, handle),
            "{provider}: no stale timer flashes after finish"
        );
    }
}

#[gpui::test]
fn large_localsend_and_taildrop_draw_immediately_at_0_ms(cx: &mut TestAppContext) {
    for provider in ["localsend", "taildrop"] {
        let (backend, _received) = Backend::test_operation_channel();
        let handle = open_with(cx, backend);
        send_job(cx, handle, 43, provider, SEND_IMMEDIATE_BYTES);
        assert!(
            drawn(cx, handle),
            "{provider}: >= 10 MiB send must draw immediately at 0 ms"
        );
    }
}

#[gpui::test]
fn deferred_large_total_bytes_surfaces_send_card_immediately(cx: &mut TestAppContext) {
    for provider in ["localsend", "taildrop"] {
        let (backend, _received) = Backend::test_operation_channel();
        let handle = open_with(cx, backend);
        // Initial job snapshot before off-loop size sum finishes has totalBytes = 0.
        send_job(cx, handle, 44, provider, 0);
        assert!(!drawn(cx, handle), "{provider}: unknown size holds at 0 ms");
        advance(cx, handle, 5);
        assert!(
            !drawn(cx, handle),
            "{provider}: still hidden at 5 ms before size lands"
        );
        // Worker finishes off-loop size sum >= 10 MiB.
        send_job(cx, handle, 44, provider, SEND_IMMEDIATE_BYTES);
        assert!(
            drawn(cx, handle),
            "{provider}: >= 10 MiB size update must surface card immediately"
        );
    }
}

#[gpui::test]
fn cancel_click_and_escape_cancel_both_localsend_and_taildrop(cx: &mut TestAppContext) {
    for provider in ["localsend", "taildrop"] {
        // Click Cancel button on Transfer Card.
        let (backend, mut received) = Backend::test_operation_channel();
        let handle = open_with(cx, backend);
        send_job(cx, handle, 51, provider, SEND_IMMEDIATE_BYTES);
        assert!(drawn(cx, handle), "{provider}: card drawn for click cancel");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        let bounds = visual.debug_bounds("op1-job-51").expect("job block bounds");
        let point = gpui::point(
            bounds.right() - gpui::px(5.),
            bounds.bottom() - gpui::px(10.),
        );
        visual.simulate_mouse_move(point, None, gpui::Modifiers::default());
        visual.simulate_mouse_down(point, gpui::MouseButton::Left, gpui::Modifiers::default());
        visual.simulate_mouse_up(point, gpui::MouseButton::Left, gpui::Modifiers::default());
        visual.run_until_parked();
        assert_eq!(
            received().as_deref(),
            Some(r#"{"c":"jobs","op":"cancel","id":51}"#),
            "{provider}: Cancel button must send jobs cancel"
        );

        // Press Escape on Transfer Card.
        let (backend, mut received) = Backend::test_operation_channel();
        let handle = open_with(cx, backend);
        send_job(cx, handle, 52, provider, SEND_IMMEDIATE_BYTES);
        assert!(
            drawn(cx, handle),
            "{provider}: card drawn for Escape cancel"
        );
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert_eq!(
            received().as_deref(),
            Some(r#"{"c":"jobs","op":"cancel","id":52}"#),
            "{provider}: Escape must send jobs cancel"
        );
    }
}

#[gpui::test]
fn airdrop_and_rclone_sends_keep_150_ms_hold_unchanged(cx: &mut TestAppContext) {
    for provider in ["airdrop", "rclone", ""] {
        let (backend, _received) = Backend::test_operation_channel();
        let handle = open_with(cx, backend);
        send_job(cx, handle, 61, provider, SEND_IMMEDIATE_BYTES);
        assert!(
            !drawn(cx, handle),
            "{provider}: non-gated send keeps 150 ms hold at 0 ms"
        );
        advance(cx, handle, 149);
        assert!(
            !drawn(cx, handle),
            "{provider}: non-gated send stays hidden at 149 ms"
        );
        advance(cx, handle, 1);
        assert!(
            drawn(cx, handle),
            "{provider}: non-gated send surfaces at 150 ms"
        );
    }
}
