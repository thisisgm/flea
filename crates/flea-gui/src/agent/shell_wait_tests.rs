use super::{call_agent, open_shell, seed_listing, send_agent, Json, TestAppContext};
use crate::{
    agent::{diff::parse_u64, presentation, request_presentation},
    visual::{number, object},
};
use flea::ipc::agent_wire as rpc;
use std::{sync::mpsc::TryRecvError, time::Duration};

fn revision(reply: &Json) -> u64 {
    reply.get("revision").and_then(parse_u64).expect("revision")
}

#[gpui::test]
fn unchanged_shell_updates_keep_the_base_for_a_combined_wait(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_listing(cx, harness.handle, 3, Some(3));
    let snapshot = call_agent(cx, &harness.send, 1, "agent.snapshot", None).unwrap();
    let base = revision(&snapshot);
    let pending = send_agent(
        &harness.send,
        1,
        "agent.wait",
        Some(object([
            ("revision_gt", number(base)),
            ("path_eq", Json::Str("/srv/files/other".into())),
        ])),
    );
    cx.run_until_parked();
    for _ in 0..24 {
        harness.handle.update(cx, |_, _, cx| cx.notify()).unwrap();
        cx.run_until_parked();
    }
    assert!(matches!(pending.try_recv(), Err(TryRecvError::Empty)));
    harness
        .handle
        .update(cx, |shell, _, cx| {
            assert_eq!(shell.agent.revision, base);
            assert_eq!(shell.agent.tracker.as_ref().unwrap().len(), 1);
            shell.panes[0].as_mut().unwrap().pane.cursor = 2;
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    assert!(matches!(pending.try_recv(), Err(TryRecvError::Empty)));
    let delta = call_agent(
        cx,
        &harness.send,
        1,
        "agent.diff",
        Some(object([("since_revision", number(base))])),
    )
    .unwrap();
    assert_eq!(delta.get("resync").and_then(Json::as_bool), Some(false));
    assert_eq!(delta.get("base_revision").and_then(parse_u64), Some(base));
    assert_eq!(revision(&delta), base + 1);
}

#[gpui::test]
fn presented_frame_alone_leaves_the_window_diff_empty(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let window = harness.handle.into();
    cx.platform()
        .window(window)
        .unwrap()
        .enable_frame_feedback();
    let snapshot = call_agent(cx, &harness.send, 1, "agent.snapshot", None).unwrap();
    let base = revision(&snapshot);
    let frame = snapshot.get("presented_frame").and_then(parse_u64).unwrap();

    cx.platform()
        .window(window)
        .unwrap()
        .simulate_frame_request(request_presentation());
    let terminal = harness
        .handle
        .update(cx, |_, window, _| presentation(window))
        .expect("read submitted frame");
    cx.platform()
        .window(window)
        .unwrap()
        .simulate_frame_terminal(terminal);
    cx.run_until_parked();

    let delta = call_agent(
        cx,
        &harness.send,
        1,
        "agent.diff",
        Some(object([("since_revision", number(base))])),
    )
    .unwrap();
    assert_eq!(delta.get("resync").and_then(Json::as_bool), Some(false));
    assert_eq!(revision(&delta), base);
    assert!(delta.get("presented_frame").and_then(parse_u64).unwrap() > frame);
    assert!(delta
        .get("updated")
        .and_then(Json::as_array)
        .unwrap()
        .is_empty());
}

#[gpui::test]
fn revision_wait_rechecks_at_50_ms_without_feedback_and_honors_deadline(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    harness
        .handle
        .update(cx, |shell, window, cx| {
            shell.open_unlock(0, "/dev/mapper/vault0", "Vault", 1024, "LUKS", window, cx);
        })
        .unwrap();
    cx.run_until_parked();
    let snapshot = call_agent(cx, &harness.send, 1, "agent.snapshot", None).unwrap();
    let base = revision(&snapshot);
    let pending = send_agent(
        &harness.send,
        1,
        "agent.wait",
        Some(object([
            ("revision_gt", number(base)),
            ("timeout_ms", number(125)),
        ])),
    );
    let timeout = send_agent(
        &harness.send,
        2,
        "agent.wait",
        Some(object([
            ("revision_gt", number(base)),
            ("path_eq", Json::Str("/srv/files/other".into())),
            ("timeout_ms", number(125)),
        ])),
    );
    cx.run_until_parked();
    harness
        .handle
        .update(cx, |_, window, _| {
            assert!(window.presented_frames().is_none())
        })
        .unwrap();

    cx.simulate_input(harness.handle.into(), "x");
    cx.advance_clock(Duration::from_millis(49));
    cx.run_until_parked();
    assert!(matches!(pending.try_recv(), Err(TryRecvError::Empty)));
    cx.advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    let reply = pending.try_recv().expect("50 ms recheck").unwrap();
    assert_eq!(revision(&reply), base + 1);

    cx.advance_clock(Duration::from_millis(74));
    cx.run_until_parked();
    assert!(matches!(timeout.try_recv(), Err(TryRecvError::Empty)));
    cx.advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    let error = timeout.try_recv().expect("125 ms deadline").unwrap_err();
    assert_eq!(error.code, rpc::TIMEOUT);
    let state = error.data.expect("timeout state");
    assert_eq!(
        state.get("path").and_then(Json::as_str),
        Some("/srv/files/work")
    );
}
