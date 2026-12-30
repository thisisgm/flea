//! Headless regressions for agent reads across clients and surface states.
use super::{call_agent, open_shell, seed_listing, BackendEvent, Json, Shell, TestAppContext};
use crate::visual::{number, object};
use flea::ipc::agent_wire as rpc;
use gpui::Context;

fn surface<'a>(reply: &'a Json, list: &str, id: &str) -> &'a Json {
    reply
        .get(list)
        .and_then(Json::as_array)
        .expect("surface list")
        .iter()
        .find(|entry| entry.get("id").and_then(Json::as_str) == Some(id))
        .expect("expected surface in reply")
}

fn revision(reply: &Json) -> u64 {
    reply
        .get("revision")
        .and_then(crate::agent::diff::parse_u64)
        .expect("reply revision")
}

fn type_passphrase(shell: &Shell, cx: &mut Context<Shell>) {
    let unlock = shell
        .rail
        .as_ref()
        .and_then(|rail| rail.unlock.as_ref())
        .expect("mounted unlock view");
    unlock.view.update(cx, |view, _| {
        view.host
            .card
            .as_mut()
            .expect("mounted unlock card")
            .field
            .type_text("super-secret-passphrase");
    });
}

#[gpui::test]
fn unlock_secret_redacted_and_act_refused_in_tier0(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_listing(cx, harness.handle, 2, Some(2));

    harness
        .handle
        .update(cx, |shell, window, cx| {
            shell.open_unlock(0, "/dev/mapper/vault0", "Vault", 1024, "LUKS", window, cx);
            type_passphrase(shell, cx);
        })
        .unwrap();
    cx.run_until_parked();

    let snap = call_agent(cx, &harness.send, 2, "agent.snapshot", None).unwrap();
    let rendered = flea::jsondoc::render_compact(&snap);
    assert!(
        !rendered.contains("super-secret-passphrase"),
        "secret must never appear in snapshot output"
    );
    let fields = surface(&snap, "surfaces", "unlock")
        .get("fields")
        .expect("unlock fields");
    assert_eq!(fields.get("has_input").and_then(Json::as_bool), Some(true));
    assert_eq!(
        fields.get("passphrase").and_then(Json::as_str),
        Some("[redacted]")
    );

    let act_err = call_agent(cx, &harness.send, 2, "agent.act", Some(object([]))).unwrap_err();
    assert_eq!(act_err.code, rpc::TIER_DISABLED);

    let unknown_err = call_agent(cx, &harness.send, 2, "agent.nope", None).unwrap_err();
    assert_eq!(unknown_err.code, rpc::METHOD_NOT_FOUND);
}

#[gpui::test]
fn child_change_preserves_client_a_baseline_when_client_b_polls(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_listing(cx, harness.handle, 5, Some(5));
    harness
        .handle
        .update(cx, |shell, window, cx| {
            shell.open_unlock(0, "/dev/mapper/vault0", "Vault", 1024, "LUKS", window, cx);
        })
        .unwrap();
    cx.run_until_parked();

    let first = call_agent(cx, &harness.send, 1, "agent.snapshot", None).unwrap();
    let first_revision = revision(&first);
    let fields = surface(&first, "surfaces", "unlock").get("fields").unwrap();
    assert_eq!(fields.get("has_input").and_then(Json::as_bool), Some(false));

    let small = || Some(object([("row_limit", number(1))]));
    let same_state = call_agent(cx, &harness.send, 2, "agent.snapshot", small()).unwrap();
    assert_eq!(revision(&same_state), first_revision);
    assert_eq!(
        surface(&same_state, "surfaces", "pane.0")
            .get("fields")
            .and_then(|fields| fields.get("viewport"))
            .and_then(|viewport| viewport.get("count")),
        Some(&number(1))
    );

    harness
        .handle
        .update(cx, |shell, _, cx| type_passphrase(shell, cx))
        .unwrap();
    cx.run_until_parked();
    harness
        .handle
        .update(cx, |shell, _, _| {
            assert_eq!(shell.agent.revision, first_revision)
        })
        .unwrap();

    let second = call_agent(cx, &harness.send, 2, "agent.snapshot", small()).unwrap();
    assert_eq!(revision(&second), first_revision + 1);
    let delta = call_agent(
        cx,
        &harness.send,
        1,
        "agent.diff",
        Some(object([("since_revision", number(first_revision))])),
    )
    .unwrap();
    assert_eq!(delta.get("resync").and_then(Json::as_bool), Some(false));
    assert_eq!(revision(&delta), revision(&second));
    let changes = surface(&delta, "updated", "unlock").get("changes").unwrap();
    assert_eq!(changes.get("has_input").and_then(Json::as_bool), Some(true));
    assert!(!delta
        .get("updated")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .any(|entry| entry.get("id").and_then(Json::as_str) == Some("pane.0")));
    let window = surface(&second, "surfaces", "window")
        .get("fields")
        .unwrap();
    assert_eq!(window.get("revision"), Some(&number(revision(&second))));
}

#[gpui::test]
fn rename_diff_clears_modal_when_bulk_becomes_inline(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_listing(cx, harness.handle, 2, Some(2));
    harness
        .handle
        .update(cx, |shell, window, cx| {
            shell.rename.paths = Some(0);
            let paths = vec![
                "/srv/files/work/first".into(),
                "/srv/files/work/second".into(),
            ];
            assert!(shell.rename_event(0, &BackendEvent::Paths(paths), window, cx));
        })
        .unwrap();
    cx.run_until_parked();
    let bulk = call_agent(cx, &harness.send, 1, "agent.snapshot", None).unwrap();
    let rename = surface(&bulk, "surfaces", "rename");
    assert_eq!(rename.get("modal").and_then(Json::as_bool), Some(true));
    assert_eq!(
        rename.get("agent_forbidden").and_then(Json::as_bool),
        Some(false)
    );

    harness
        .handle
        .update(cx, |shell, window, cx| {
            shell.rename.bulk = None;
            assert!(shell.rename_open(0, 1, window, cx));
        })
        .unwrap();
    cx.run_until_parked();
    let inline = call_agent(
        cx,
        &harness.send,
        1,
        "agent.diff",
        Some(object([("since_revision", number(revision(&bulk)))])),
    )
    .unwrap();
    let rename = surface(&inline, "updated", "rename");
    assert_eq!(rename.get("modal").and_then(Json::as_bool), Some(false));
    assert_eq!(
        rename
            .get("changes")
            .and_then(|changes| changes.get("mode"))
            .and_then(Json::as_str),
        Some("inline")
    );
}

#[gpui::test]
fn absent_rail_is_closed_for_wait_and_snapshot(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    harness
        .handle
        .update(cx, |shell, _, _| {
            shell.rail = None;
            shell.input.blocked = true;
        })
        .unwrap();
    let wait = call_agent(
        cx,
        &harness.send,
        1,
        "agent.wait",
        Some(object([("surface_closed", Json::Str("rail".into()))])),
    );
    assert!(wait.is_ok());
    let snap = call_agent(cx, &harness.send, 1, "agent.snapshot", None).unwrap();
    assert_eq!(
        surface(&snap, "closed_surfaces", "rail")
            .get("open")
            .and_then(Json::as_bool),
        Some(false)
    );
    let window = surface(&snap, "surfaces", "window").get("fields").unwrap();
    assert_eq!(
        snap.get("modal_blocking").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(snap.get("modal_blocking"), window.get("modal_blocking"));
}

#[gpui::test]
fn child_input_wakes_revision_wait_without_another_snapshot(cx: &mut TestAppContext) {
    use super::send_agent;
    use std::sync::mpsc::TryRecvError;

    const CLIENT: u64 = 1;
    const DEVICE_BYTES: u64 = 1024;
    let harness = open_shell(cx);
    let window = harness.handle.into();
    cx.platform()
        .window(window)
        .unwrap()
        .enable_frame_feedback();
    harness
        .handle
        .update(cx, |shell, window, cx| {
            shell.open_unlock(
                0,
                "/dev/mapper/vault0",
                "Vault",
                DEVICE_BYTES,
                "LUKS",
                window,
                cx,
            );
        })
        .expect("mount unlock view");
    cx.run_until_parked();
    let before = call_agent(cx, &harness.send, CLIENT, "agent.snapshot", None)
        .expect("read initial snapshot");
    let first_revision = revision(&before);
    let pending = send_agent(
        &harness.send,
        CLIENT,
        "agent.wait",
        Some(object([("revision_gt", number(first_revision))])),
    );
    cx.run_until_parked();
    assert!(matches!(pending.try_recv(), Err(TryRecvError::Empty)));

    let present = |cx: &mut TestAppContext| {
        cx.platform()
            .window(window)
            .unwrap()
            .simulate_frame_request(crate::agent::request_presentation());
        let terminal = harness
            .handle
            .update(cx, |_, window, _| crate::agent::presentation(window))
            .expect("read submitted frame");
        cx.platform()
            .window(window)
            .unwrap()
            .simulate_frame_terminal(terminal);
        cx.run_until_parked();
    };
    present(cx);
    assert!(matches!(pending.try_recv(), Err(TryRecvError::Empty)));

    cx.simulate_input(window, "x");
    cx.run_until_parked();
    assert!(matches!(pending.try_recv(), Err(TryRecvError::Empty)));
    present(cx);
    let result = pending
        .try_recv()
        .expect("child input should wake the wait")
        .expect("revision predicate matched");
    assert!(revision(&result) > first_revision);

    let diff = call_agent(
        cx,
        &harness.send,
        CLIENT,
        "agent.diff",
        Some(object([("since_revision", number(first_revision))])),
    )
    .expect("read child delta from the original revision");
    assert_eq!(
        surface(&diff, "updated", "unlock")
            .get("changes")
            .and_then(|fields| fields.get("has_input"))
            .and_then(Json::as_bool),
        Some(true)
    );
}

#[gpui::test]
fn pane_snapshot_reports_its_remembered_sort(cx: &mut TestAppContext) {
    use crate::navigation::folder_state::Order;

    const CLIENT: u64 = 1;
    let harness = open_shell(cx);
    let remembered = Order {
        key: "size",
        desc: true,
    };
    harness
        .handle
        .update(cx, |shell, _, _| {
            let pane = shell.panes[0].as_mut().expect("mounted pane");
            let mut folders = pane.nav.folders.borrow_mut();
            folders.global = Order::default();
            folders.remember_sort = true;
            folders.remember(&pane.path, remembered);
            pane.nav.order = folders.order_for(&pane.path);
            assert_ne!(pane.nav.order, folders.global);
        })
        .expect("set the remembered order");
    let snapshot =
        call_agent(cx, &harness.send, CLIENT, "agent.snapshot", None).expect("read pane snapshot");
    let sort = surface(&snapshot, "surfaces", "pane.0")
        .get("fields")
        .and_then(|fields| fields.get("sort"))
        .expect("pane sort");
    assert_eq!(sort.get("by").and_then(Json::as_str), Some(remembered.key));
    assert_eq!(
        sort.get("desc").and_then(Json::as_bool),
        Some(remembered.desc)
    );
}
