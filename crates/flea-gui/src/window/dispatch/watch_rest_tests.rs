//! A folder another program keeps writing to: how often it is listed again, and what is painted for it.
use super::*;
use flea::protocol::Reply;
use gpui::WindowVisibility;
use std::time::Duration;

fn changed(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let path = "/files".into();
    receive(shell, cx, BackendEvent::Changed { path });
}

// The re-list's two lines, with no clock moved.
fn answer(shell: &Entity<Shell>, cx: &mut VisualTestContext, listing: usize) {
    let path = "/files".into();
    let total = TOTAL;
    let first = shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        pane.swap.pending.as_ref().unwrap().first
    });
    for reply in [
        Reply::Listed { path, total },
        Reply::Rows {
            start: 0,
            rows: rows(&names(first)),
            listing,
        },
    ] {
        let event = shell.read_with(cx, |shell, _| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            match reply {
                Reply::Listed { .. } => BackendEvent::test_listed(reply, Default::default(), pane),
                rows => BackendEvent::test_answer(rows, pane),
            }
        });
        receive(shell, cx, event);
    }
}

// Ten seconds of a changed line every 100 ms, the backend's own rhythm, against re-lists that cost `cost` ms.
fn written_to(shell: &Entity<Shell>, cx: &mut VisualTestContext, cost: u64) -> usize {
    let before = lists(shell, cx);
    let (mut asked, mut lands) = (before, None);
    for at in 0..1000_u64 {
        if at % 10 == 0 {
            changed(shell, cx);
        }
        if lands == Some(at) {
            lands = None;
            answer(shell, cx, 1 + asked);
        }
        cx.advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
        let now = lists(shell, cx);
        if now > asked {
            asked = now;
            lands = Some(at + 1 + cost / 10);
        }
    }
    asked - before
}

fn rested(cx: &mut TestAppContext, cost: u64) -> usize {
    let (shell, mut cx, _lines, _all) = hundred_k(cx);
    draw(&mut cx);
    let count = written_to(&shell, &mut cx, cost);
    close(&shell, &mut cx);
    count
}

#[gpui::test]
fn a_cheap_folder_keeps_the_400_ms_rhythm(cx: &mut TestAppContext) {
    assert_eq!(rested(cx, 10), 25);
}

#[gpui::test]
fn a_costly_folder_rests_twenty_times_its_re_list(cx: &mut TestAppContext) {
    assert_eq!(rested(cx, 60), 10);
}

#[gpui::test]
fn the_slowest_folder_rests_three_seconds(cx: &mut TestAppContext) {
    assert_eq!(rested(cx, 1000), 3);
}

#[gpui::test]
fn the_last_change_is_listed_and_the_next_quiet_one_is_as_fast_as_the_first(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _lines, _all) = hundred_k(cx);
    draw(&mut cx);
    let before = lists(&shell, &mut cx);
    let wait = |cx: &mut VisualTestContext, ms| {
        cx.advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };
    changed(&shell, &mut cx);
    wait(&mut cx, 400);
    assert_eq!(lists(&shell, &mut cx), before + 1);
    // The burst's last line comes while the list is out, and that list costs 110 ms.
    changed(&shell, &mut cx);
    wait(&mut cx, 110);
    answer(&shell, &mut cx, 2);
    wait(&mut cx, 1999);
    assert_eq!(lists(&shell, &mut cx), before + 1);
    wait(&mut cx, 1);
    assert_eq!(lists(&shell, &mut cx), before + 2);
    answer(&shell, &mut cx, 3);
    wait(&mut cx, 5000);
    assert_eq!(lists(&shell, &mut cx), before + 2, "nothing was owed");
    changed(&shell, &mut cx);
    wait(&mut cx, 399);
    assert_eq!(lists(&shell, &mut cx), before + 2);
    wait(&mut cx, 1);
    assert_eq!(lists(&shell, &mut cx), before + 3);
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_hidden_window_lists_once_when_seen_and_at_once_for_its_own_write(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines, _all) = hundred_k(cx);
    draw(&mut cx);
    let before = lists(&shell, &mut cx);
    cx.simulate_visibility_change(WindowVisibility::Hidden);
    assert_eq!(written_to(&shell, &mut cx, 10), 0);
    cx.simulate_visibility_change(WindowVisibility::Visible);
    cx.run_until_parked();
    assert_eq!(lists(&shell, &mut cx), before + 1);
    answer(&shell, &mut cx, 2);
    cx.advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(lists(&shell, &mut cx), before + 1, "once");

    cx.simulate_visibility_change(WindowVisibility::Hidden);
    changed(&shell, &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            let now = host.pane.now();
            host.nav.refresh_after_transfer(&mut host.pane, &[], now);
            shell.run_navigation(0, window, cx);
        })
    });
    assert_eq!(
        lists(&shell, &mut cx),
        before + 2,
        "a finished paste waits for nobody"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_reader_outside_gets_a_hidden_window_listed(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines, _all) = hundred_k(cx);
    draw(&mut cx);
    let before = lists(&shell, &mut cx);
    cx.simulate_visibility_change(WindowVisibility::Hidden);
    changed(&shell, &mut cx);
    cx.advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(lists(&shell, &mut cx), before);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.watch_seen(true, window, cx));
    });
    cx.advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(lists(&shell, &mut cx), before + 1);
    close(&shell, &mut cx);
}

fn answer_total(shell: &Entity<Shell>, cx: &mut VisualTestContext, listing: usize, total: usize) {
    let path = "/files".into();
    let first = shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        pane.swap.pending.as_ref().unwrap().first.min(total)
    });
    for reply in [
        Reply::Listed { path, total },
        Reply::Rows {
            start: 0,
            rows: rows(&names(first)),
            listing,
        },
    ] {
        let event = shell.read_with(cx, |shell, _| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            match reply {
                Reply::Listed { .. } => BackendEvent::test_listed(reply, Default::default(), pane),
                rows => BackendEvent::test_answer(rows, pane),
            }
        });
        receive(shell, cx, event);
    }
}

fn agent_call(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    method: &str,
    params: Option<flea::jsondoc::Json>,
) -> std::sync::mpsc::Receiver<Result<flea::jsondoc::Json, flea::ipc::agent_wire::Error>> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let request = crate::ipc::server::AgentRequest {
        client_id: 1,
        method: method.into(),
        params,
        answer: tx,
    };
    cx.update(|window, app| {
        shell.update(app, |shell, cx| {
            shell.ipc(crate::ipc::server::Event::AgentCall(request), window, cx);
        });
    });
    rx
}

#[gpui::test]
fn agent_wait_wakes_on_folder_change_while_window_is_hidden(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines, _all) = hundred_k(cx);
    draw(&mut cx);
    let before = lists(&shell, &mut cx);
    cx.simulate_visibility_change(WindowVisibility::Hidden);

    let snap_rx = agent_call(&shell, &mut cx, "agent.snapshot", None);
    let snap = snap_rx
        .try_recv()
        .expect("clean hidden snapshot answers immediately")
        .expect("snapshot ok");
    let revision = snap
        .get("revision")
        .and_then(flea::jsondoc::Json::as_f64)
        .expect("snapshot has revision") as u64;

    let wait_params = flea::jsondoc::parse(&format!(
        r#"{{"revision_gt":{revision},"timeout_ms":10000}}"#
    ))
    .expect("valid wait params");
    let wait_rx = agent_call(&shell, &mut cx, "agent.wait", Some(wait_params));
    assert!(wait_rx.try_recv().is_err(), "wait is pending before change");

    // Folder changes while hidden and an agent.wait is pending: must not rest unseen.
    changed(&shell, &mut cx);
    cx.advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert_eq!(
        lists(&shell, &mut cx),
        before + 1,
        "hidden window with pending agent.wait must re-list after change"
    );
    answer_total(&shell, &mut cx, 2, TOTAL + 3);
    cx.run_until_parked();

    let waited = wait_rx
        .try_recv()
        .expect("agent.wait must wake once hidden re-list lands")
        .expect("agent.wait succeeds");
    let next_rev = waited
        .get("revision")
        .and_then(flea::jsondoc::Json::as_f64)
        .expect("wait reports new revision") as u64;
    assert!(
        next_rev > revision,
        "wait revision must advance past {revision}: {waited:?}"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn first_ipc_snapshot_on_hidden_window_returns_fresh_rows(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines, _all) = hundred_k(cx);
    draw(&mut cx);
    let before = lists(&shell, &mut cx);
    cx.simulate_visibility_change(WindowVisibility::Hidden);

    // Folder grows while hidden and nobody reads it: stays silent for 5 s.
    changed(&shell, &mut cx);
    cx.advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(
        lists(&shell, &mut cx),
        before,
        "idle hidden window does not re-list"
    );

    // First agent.snapshot triggers the owed re-list and holds its answer until fresh rows land.
    let snap_rx = agent_call(&shell, &mut cx, "agent.snapshot", None);
    assert_eq!(
        lists(&shell, &mut cx),
        before + 1,
        "first hidden snapshot immediately sends the owed re-list"
    );
    assert!(
        snap_rx.try_recv().is_err(),
        "snapshot must wait for fresh rows instead of returning stale total"
    );

    let fresh_total = TOTAL + 3;
    answer_total(&shell, &mut cx, 2, fresh_total);
    cx.run_until_parked();

    let snap = snap_rx
        .try_recv()
        .expect("first snapshot answers as soon as fresh rows land")
        .expect("snapshot ok");
    let pane0 = snap
        .get("surfaces")
        .and_then(flea::jsondoc::Json::as_array)
        .and_then(|surfaces| {
            surfaces
                .iter()
                .find(|s| s.get("id").and_then(flea::jsondoc::Json::as_str) == Some("pane.0"))
        })
        .expect("snapshot has pane.0 surface");
    let got_total = pane0
        .get("fields")
        .and_then(|f| f.get("total"))
        .and_then(flea::jsondoc::Json::as_f64);
    assert_eq!(
        got_total,
        Some(fresh_total as f64),
        "first snapshot on hidden window must return fresh total: {snap:?}"
    );
    close(&shell, &mut cx);
}

#[path = "watch_rest_ipc_tests.rs"]
mod ipc_probes;
