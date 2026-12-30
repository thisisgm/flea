//! Regression tests for hidden-window IPC deferral, client disconnect, fast polling, and timeout.
use super::*;
use flea::ipc::agent_wire;
use flea::jsondoc::Json;

type Got = std::sync::mpsc::Receiver<Result<Json, agent_wire::Error>>;

fn hidden_stale(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx, lines, _all) = hundred_k(cx);
    std::mem::forget(lines);
    draw(&mut cx);
    cx.simulate_visibility_change(WindowVisibility::Hidden);
    changed(&shell, &mut cx);
    cx.advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    (shell, cx)
}

fn pane0_total(snap: &Json) -> Option<f64> {
    snap.get("surfaces")
        .and_then(Json::as_array)
        .and_then(|s| {
            s.iter()
                .find(|s| s.get("id").and_then(Json::as_str) == Some("pane.0"))
        })
        .and_then(|p| p.get("fields"))
        .and_then(|f| f.get("total"))
        .and_then(Json::as_f64)
}

fn tick(cx: &mut VisualTestContext, ms: u64) {
    cx.advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

fn send_ipc(shell: &Entity<Shell>, cx: &mut VisualTestContext, event: crate::ipc::server::Event) {
    cx.update(|w, app| shell.update(app, |s, cx| s.ipc(event, w, cx)));
}

#[gpui::test]
fn hidden_snapshot_waits_for_paths_and_list_when_marks_sit_outside_held_rows(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, lines, _all) = hundred_k(cx);
    std::mem::forget(lines);
    draw(&mut cx);
    shell.update(&mut cx, |s, _| {
        *s.panes[0].as_mut().unwrap().selected = vec![1, 50_000];
    });
    cx.simulate_visibility_change(WindowVisibility::Hidden);
    changed(&shell, &mut cx);
    tick(&mut cx, 5000);

    let before = lists(&shell, &mut cx);
    let snap_rx = agent_call(&shell, &mut cx, "agent.snapshot", None);
    assert_eq!(
        lists(&shell, &mut cx),
        before,
        "paths request goes out before list when a mark sits outside held rows"
    );
    assert!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().nav.awaits_names()),
        "pane awaits names before sending list"
    );
    assert!(
        snap_rx.try_recv().is_err(),
        "snapshot must wait while watched re-list is still fetching marked paths"
    );

    // Paths answer arrives and kicks off the watched list; snapshot must STILL wait for list rows!
    receive(
        &shell,
        &mut cx,
        BackendEvent::Paths(vec!["/files/file-50000".into()]),
    );
    cx.run_until_parked();
    assert_eq!(
        lists(&shell, &mut cx),
        before + 1,
        "watched list goes out once marked paths land"
    );
    assert!(
        snap_rx.try_recv().is_err(),
        "snapshot must keep waiting after paths until the watched list lands fresh rows"
    );

    let fresh_total = TOTAL + 4;
    answer_total(&shell, &mut cx, 2, fresh_total);
    cx.run_until_parked();

    let snap = snap_rx
        .try_recv()
        .expect("snapshot answers once watched list lands")
        .expect("snapshot ok");
    assert_eq!(pane0_total(&snap), Some(fresh_total as f64));
    assert!(shell.read_with(&cx, |s, _| s.pending_ipc.is_empty()
        && s.ipc_watch_timer.is_none()));
    close(&shell, &mut cx);
}

#[gpui::test]
fn disconnecting_client_purges_pending_ipc_and_never_re_adds_client(cx: &mut TestAppContext) {
    let (shell, mut cx) = hidden_stale(cx);
    let dropped_rx = agent_call(&shell, &mut cx, "agent.snapshot", None);
    drop(dropped_rx);
    assert_eq!(shell.read_with(&cx, |s, _| s.pending_ipc.len()), 1);

    send_ipc(
        &shell,
        &mut cx,
        crate::ipc::server::Event::AgentDisconnect { client_id: 1 },
    );
    assert!(
        shell.read_with(&cx, |s, _| s.pending_ipc.is_empty()
            && s.ipc_watch_timer.is_none()),
        "disconnect drops queued calls for that client and cancels idle timer"
    );

    answer_total(&shell, &mut cx, 2, TOTAL + 3);
    cx.run_until_parked();
    shell.read_with(&cx, |s, _| {
        assert!(
            s.agent.active_clients.is_empty(),
            "disconnected client must never be re-added after watched list lands"
        );
        assert!(
            s.agent.tracker.is_none(),
            "agent tracker stays released when no active clients remain"
        );
    });
    close(&shell, &mut cx);
}

#[gpui::test]
fn fast_polling_ipc_reader_on_hidden_window_respects_rest_interval(cx: &mut TestAppContext) {
    let (shell, mut cx) = hidden_stale(cx);
    let before = lists(&shell, &mut cx);
    let (mut asked, mut lands, mut out) = (before, None, None::<Got>);
    let mut answered = 0;
    for at in 0..1000_u64 {
        if at % 10 == 0 {
            changed(&shell, &mut cx);
        }
        if out.as_ref().is_some_and(|rx| rx.try_recv().is_ok()) {
            out = None;
            answered += 1;
        }
        if out.is_none() && at % 5 == 0 {
            out = Some(agent_call(&shell, &mut cx, "agent.hello", None));
        }
        if lands == Some(at) {
            lands = None;
            answer(&shell, &mut cx, 1 + asked);
        }
        tick(&mut cx, 10);
        let now = lists(&shell, &mut cx);
        if now > asked {
            asked = now;
            lands = Some(at + 12);
        }
    }
    let relists = asked - before;
    assert!(
        relists <= 10,
        "fast polling reader must respect rest interval (got {relists} relists, {answered} answers)"
    );
    assert!(
        relists >= 1 && answered > 0,
        "reader still gets served (relists={relists}, answered={answered})"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn slow_hidden_watch_times_out_cleanly_instead_of_returning_stale_rows(cx: &mut TestAppContext) {
    let (shell, mut cx) = hidden_stale(cx);
    let before = lists(&shell, &mut cx);
    let a = agent_call(&shell, &mut cx, "agent.snapshot", None);
    tick(&mut cx, 700);
    let b = agent_call(&shell, &mut cx, "agent.snapshot", None);
    tick(&mut cx, 799);
    assert!(a.try_recv().is_err() && b.try_recv().is_err());

    // At 1500 ms the watched list is still in flight: both calls time out cleanly, never stale Ok.
    tick(&mut cx, 1);
    let err_a = a
        .try_recv()
        .expect("a settled")
        .expect_err("a must time out, not return stale");
    let err_b = b
        .try_recv()
        .expect("b settled")
        .expect_err("b must time out, not return stale");
    assert_eq!(err_a.code, agent_wire::TIMEOUT);
    assert_eq!(err_b.code, agent_wire::TIMEOUT);
    assert!(shell.read_with(&cx, |s, _| s.pending_ipc.is_empty()
        && s.ipc_watch_timer.is_none()));

    // A later call while still in flight arms a fresh timer and also times out cleanly without spawning extra lists.
    let c = agent_call(&shell, &mut cx, "agent.snapshot", None);
    assert_eq!(lists(&shell, &mut cx), before + 1);
    tick(&mut cx, 1500);
    let err_c = c
        .try_recv()
        .expect("c settled")
        .expect_err("c must time out");
    assert_eq!(err_c.code, agent_wire::TIMEOUT);
    assert!(shell.read_with(&cx, |s, _| s.pending_ipc.is_empty()
        && s.ipc_watch_timer.is_none()));
    close(&shell, &mut cx);
}

#[gpui::test]
fn hidden_ipc_queue_flushes_on_backend_failure_drain_refusal_and_many_waiters(
    cx: &mut TestAppContext,
) {
    // 1. Multiple queued calls + agent.wait wake together on fresh rows.
    let (shell, mut cx) = hidden_stale(cx);
    let before = lists(&shell, &mut cx);
    let got: Vec<Got> = (0..5)
        .map(|_| agent_call(&shell, &mut cx, "agent.snapshot", None))
        .collect();
    let w = agent_call(
        &shell,
        &mut cx,
        "agent.wait",
        Some(flea::jsondoc::parse(r#"{"revision_gt":999,"timeout_ms":3000}"#).unwrap()),
    );
    assert_eq!(lists(&shell, &mut cx), before + 1);
    assert!(shell.read_with(&cx, |s, _| s.agent.has_pending_waits()));
    answer_total(&shell, &mut cx, 2, TOTAL + 3);
    cx.run_until_parked();
    for rx in &got {
        let snap = rx.try_recv().expect("queued call answered").expect("ok");
        assert_eq!(pane0_total(&snap), Some((TOTAL + 3) as f64));
    }
    tick(&mut cx, 3000);
    assert!(w.try_recv().is_ok());
    close(&shell, &mut cx);

    // 2. Backend failure flushes queued calls immediately without waiting 1500 ms.
    let (shell, mut cx) = hidden_stale(&mut cx);
    let a = agent_call(&shell, &mut cx, "agent.snapshot", None);
    receive(
        &shell,
        &mut cx,
        BackendEvent::Failed(crate::backend::Failure {
            key: "window.backend_reader",
            detail: "x".into(),
        }),
    );
    assert!(
        a.try_recv().is_ok(),
        "backend failure flushes queued call immediately"
    );
    assert!(shell.read_with(&cx, |s, _| s.pending_ipc.is_empty()
        && s.ipc_watch_timer.is_none()));

    // 3. Backend Refused on scan flushes queued calls immediately.
    let (shell, mut cx) = hidden_stale(&mut cx);
    let a = agent_call(&shell, &mut cx, "agent.snapshot", None);
    receive(
        &shell,
        &mut cx,
        BackendEvent::Refused {
            operation: "scan".into(),
            path: "/files".into(),
            message: "permission denied".into(),
            mode: 0,
        },
    );
    assert!(
        a.try_recv().is_ok(),
        "refused scan flushes queued call immediately"
    );
    assert!(shell.read_with(&cx, |s, _| s.pending_ipc.is_empty()
        && s.ipc_watch_timer.is_none()));
    close(&shell, &mut cx);

    // 4. Quit fails queued calls cleanly with SHUTDOWN immediately.
    let (shell, mut cx) = hidden_stale(&mut cx);
    let a = agent_call(&shell, &mut cx, "agent.snapshot", None);
    send_ipc(&shell, &mut cx, crate::ipc::server::Event::Quit);
    cx.run_until_parked();
    let err = a
        .try_recv()
        .expect("quit settles queued call")
        .expect_err("shutdown error");
    assert_eq!(err.code, agent_wire::SHUTDOWN);
}
