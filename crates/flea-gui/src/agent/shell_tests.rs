//! Deterministic GPUI headless Shell proofs for Rule 1, Rule 6, redaction, diff, and wait.
use crate::{
    backend::{Backend, Event as BackendEvent},
    ipc::server::{AgentRequest, Event},
    state::Shell,
    visual::{number, object},
    window::{
        locale::Snapshot,
        startup::{Arguments, Launch, Settings},
    },
};
use flea::{
    ipc::agent_wire as rpc,
    jsondoc::Json,
    protocol::{Reply, RowFacts},
};
use gpui::{TestAppContext, WindowHandle};
use std::{
    sync::{mpsc, Arc},
    time::Duration,
};

type RequestPoll = Box<dyn FnMut() -> Option<String> + Send>;
struct CapturedRequests(std::sync::Mutex<Option<RequestPoll>>);
impl gpui::Global for CapturedRequests {}

struct Harness {
    handle: WindowHandle<Shell>,
    send: async_channel::Sender<Event>,
    poll_backend: RequestPoll,
}

fn open_shell(cx: &mut TestAppContext) -> Harness {
    cx.update(|cx| {
        cx.set_global(CapturedRequests(std::sync::Mutex::new(None)));
        cx.set_global(crate::state::constructor_fixture::Services {
            backend: |_, cx| {
                let (backend, poll) = Backend::test_window_lines();
                if let Some(slot) = cx.try_global::<CapturedRequests>() {
                    if let Ok(mut guard) = slot.0.lock() {
                        if guard.is_none() {
                            *guard = Some(Box::new(poll));
                        }
                    }
                }
                Ok(backend)
            },
            monitor: None,
        })
    });
    let (send, events) = async_channel::bounded(16);
    let handle = cx.add_window(|window, cx| {
        let locale = Snapshot {
            revision: 1,
            catalog: Arc::new(crate::test_catalogs::english()),
        };
        let settings = Settings::from_json(flea::jsondoc::parse("{}").unwrap());
        let launch = Launch::resolve(
            settings,
            Arguments {
                path: Some("/srv/files/work".into()),
                select: None,
            },
            "/srv/files",
        );
        Shell::new(launch, locale, events, window, cx)
    });
    cx.run_until_parked();
    let poll_backend = cx
        .update(|cx| cx.global::<CapturedRequests>().0.lock().unwrap().take())
        .expect("backend request poller captured");
    Harness {
        handle,
        send,
        poll_backend,
    }
}

fn send_agent(
    send: &async_channel::Sender<Event>,
    client_id: u64,
    method: &str,
    params: Option<Json>,
) -> mpsc::Receiver<Result<Json, rpc::Error>> {
    let (answer, rx) = mpsc::sync_channel(1);
    send.try_send(Event::AgentCall(AgentRequest {
        client_id,
        method: method.into(),
        params,
        answer,
    }))
    .unwrap();
    rx
}

fn call_agent(
    cx: &mut TestAppContext,
    send: &async_channel::Sender<Event>,
    client_id: u64,
    method: &str,
    params: Option<Json>,
) -> Result<Json, rpc::Error> {
    let rx = send_agent(send, client_id, method, params);
    cx.run_until_parked();
    rx.try_recv().expect("agent call should reply")
}

fn seed_listing(
    cx: &mut TestAppContext,
    handle: WindowHandle<Shell>,
    total: usize,
    requested_rows: Option<usize>,
) -> usize {
    let count = handle
        .update(cx, |shell, window, cx| {
            let first = shell.panes[0].as_ref().unwrap().pane.first_count();
            let count = requested_rows.unwrap_or(first).min(first).min(total);
            let rows: Vec<RowFacts> = (0..count)
                .map(|i| RowFacts {
                    name: if i == 0 {
                        "notes_\u{202e}txt.sh".into()
                    } else {
                        format!("item-{i:05}.txt")
                    },
                    size: (i as u64) * 10,
                    ..RowFacts::default()
                })
                .collect();
            for reply in [
                Reply::Listed {
                    path: "/srv/files/work".into(),
                    total,
                },
                Reply::Rows {
                    start: 0,
                    rows,
                    listing: 1,
                },
            ] {
                shell.receive(0, BackendEvent::Reply(reply), window, cx);
            }
            count
        })
        .unwrap();
    cx.run_until_parked();
    count
}

#[gpui::test]
fn rule1_and_rule6_snapshot_and_query_stay_viewport_bounded_with_zero_backend_io(
    cx: &mut TestAppContext,
) {
    let mut harness = open_shell(cx);
    let held_count = seed_listing(cx, harness.handle, 100_000, None);
    assert!(held_count > 100, "default window holds more than 100 rows");
    while (harness.poll_backend)().is_some() {}

    let snap = call_agent(
        cx,
        &harness.send,
        1,
        "agent.snapshot",
        Some(object([("row_limit", number(500))])),
    )
    .unwrap();
    assert_eq!(
        snap.get("untrusted_content").and_then(Json::as_bool),
        Some(true)
    );
    let surfaces = snap.get("surfaces").and_then(Json::as_array).unwrap();
    let pane0 = surfaces
        .iter()
        .find(|s| s.get("id").and_then(Json::as_str) == Some("pane.0"))
        .unwrap();
    let fields = pane0.get("fields").unwrap();
    assert_eq!(fields.get("total").and_then(Json::as_f64), Some(100_000.0));
    let rows = fields
        .get("viewport")
        .and_then(|v| v.get("rows"))
        .and_then(Json::as_array)
        .unwrap();
    assert_eq!(rows.len(), 100, "Rule 1 hard cap of 100 rows");
    assert_eq!(
        rows[0].get("name").and_then(Json::as_str),
        Some("notes_txt.sh"),
        "bidi override stripped from filename"
    );

    let closed = snap
        .get("closed_surfaces")
        .and_then(Json::as_array)
        .unwrap();
    for expected_closed in ["pane.1", "quick_look", "settings", "properties", "unlock"] {
        assert!(
            closed
                .iter()
                .any(|c| c.get("id").and_then(Json::as_str) == Some(expected_closed)),
            "expected {expected_closed} in closed_surfaces"
        );
    }

    let query = call_agent(
        cx,
        &harness.send,
        1,
        "agent.query",
        Some(object([
            ("surface", Json::Str("pane.0".into())),
            ("text", Json::Str("item-000".into())),
            ("from", number(0)),
            ("limit", number(20)),
        ])),
    )
    .unwrap();
    assert_eq!(
        query.get("items").and_then(Json::as_array).unwrap().len(),
        20
    );
    assert!(query.get("more").and_then(Json::as_f64).unwrap() > 0.0);

    // Rule 1 proof: ZERO backend requests sent by snapshot or query.
    assert!(
        (harness.poll_backend)().is_none(),
        "snapshot/query must never emit backend requests"
    );

    // Rule 6 proof: closed views stayed completely unmounted.
    harness
        .handle
        .update(cx, |shell, _, _| {
            assert!(shell.panes[1].is_none());
            assert!(shell.quick_look.is_none());
            assert!(shell.settings.panel.is_none());
            assert!(shell.properties.is_none());
            assert!(shell.overlay.is_none());
        })
        .unwrap();
}

#[gpui::test]
fn unlock_secret_redacted_and_act_refused_in_tier0(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_listing(cx, harness.handle, 2, Some(2));

    harness
        .handle
        .update(cx, |shell, window, cx| {
            shell.open_unlock(0, "/dev/mapper/vault0", "Vault", 1024, "LUKS", window, cx);
            if let Some(unlock) = shell.rail.as_ref().and_then(|r| r.unlock.as_ref()) {
                unlock.view.update(cx, |view, _| {
                    if let Some(card) = view.host.card.as_mut() {
                        card.field.type_text("super-secret-passphrase");
                    }
                });
            }
        })
        .unwrap();
    cx.run_until_parked();

    let snap = call_agent(cx, &harness.send, 2, "agent.snapshot", None).unwrap();
    let rendered = flea::jsondoc::render_compact(&snap);
    assert!(
        !rendered.contains("super-secret-passphrase"),
        "secret must never appear in snapshot output"
    );
    let surfaces = snap.get("surfaces").and_then(Json::as_array).unwrap();
    let unlock = surfaces
        .iter()
        .find(|s| s.get("id").and_then(Json::as_str) == Some("unlock"))
        .expect("unlock surface should be open");
    assert_eq!(
        unlock
            .get("fields")
            .and_then(|f| f.get("passphrase"))
            .and_then(Json::as_str),
        Some("[redacted]")
    );

    let act_err = call_agent(cx, &harness.send, 2, "agent.act", Some(object([]))).unwrap_err();
    assert_eq!(act_err.code, rpc::TIER_DISABLED);

    let unknown_err = call_agent(cx, &harness.send, 2, "agent.nope", None).unwrap_err();
    assert_eq!(unknown_err.code, rpc::METHOD_NOT_FOUND);
}

#[gpui::test]
fn diff_wait_settlement_timeout_and_disconnect_trim_idle(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_listing(cx, harness.handle, 3, Some(3));

    let hello = call_agent(cx, &harness.send, 10, "agent.hello", None).unwrap();
    assert_eq!(
        hello
            .get("policy")
            .and_then(|p| p.get("tier0"))
            .and_then(Json::as_bool),
        Some(true)
    );
    let rev0 = hello.get("revision").and_then(Json::as_f64).unwrap() as u64;

    let _snap = call_agent(cx, &harness.send, 10, "agent.snapshot", None).unwrap();
    let wait_rx = send_agent(
        &harness.send,
        10,
        "agent.wait",
        Some(object([
            ("revision_gt", number(rev0)),
            ("timeout_ms", number(500)),
        ])),
    );
    cx.run_until_parked();
    assert!(
        wait_rx.try_recv().is_err(),
        "wait stays pending before change"
    );

    // Mutate Shell state and notify -> bumps revision and wakes wait.
    harness
        .handle
        .update(cx, |shell, _, cx| {
            if let Some(host) = shell.panes[0].as_mut() {
                host.pane.cursor = 2;
            }
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    let settled = wait_rx
        .try_recv()
        .expect("wait should wake on revision bump")
        .unwrap();
    let rev1 = settled.get("revision").and_then(Json::as_f64).unwrap() as u64;
    assert!(rev1 > rev0);

    let diff = call_agent(
        cx,
        &harness.send,
        10,
        "agent.diff",
        Some(object([("since_revision", number(rev0))])),
    )
    .unwrap();
    assert_eq!(diff.get("resync").and_then(Json::as_bool), Some(false));
    assert!(!diff
        .get("updated")
        .and_then(Json::as_array)
        .unwrap()
        .is_empty());

    // Timeout expiry test (deterministic virtual clock).
    let timeout_rx = send_agent(
        &harness.send,
        10,
        "agent.wait",
        Some(object([
            ("path_eq", Json::Str("/srv/files/never".into())),
            ("timeout_ms", number(25)),
        ])),
    );
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(30));
    cx.run_until_parked();
    let err = timeout_rx
        .try_recv()
        .expect("wait should time out")
        .unwrap_err();
    assert_eq!(err.code, rpc::TIMEOUT);

    // Pending wait cancelled and tracker trimmed on last client disconnect.
    let _dangling = send_agent(
        &harness.send,
        10,
        "agent.wait",
        Some(object([
            ("surface_open", Json::Str("settings".into())),
            ("timeout_ms", number(5000)),
        ])),
    );
    cx.run_until_parked();
    harness
        .send
        .try_send(Event::AgentDisconnect { client_id: 10 })
        .unwrap();
    cx.run_until_parked();
    harness
        .handle
        .update(cx, |shell, _, _| {
            assert!(shell.agent.active_clients.is_empty());
            assert!(shell.agent.tracker.is_none());
            assert!(shell.agent.waits.is_empty());
            assert!(shell.agent.presented_watch.is_none());
        })
        .unwrap();
}
