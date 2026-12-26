use flea::ipc::agent_wire as rpc;
use flea::jsondoc::{self, Json};
use std::process::Command;

#[path = "mcp_support/batch_limits.rs"]
mod batch_limits;
#[path = "mcp_support/client.rs"]
mod client;
#[path = "mcp_support/mock.rs"]
mod mock;
#[path = "mcp_support/transport.rs"]
mod transport;

use client::Client;
use mock::{MockMode, MockWindow, Runtime};

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_flea"));
    command
        .arg("mcp")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY");
    command
}

#[test]
fn flea_help_lists_the_mcp_command() {
    let output = Command::new(env!("CARGO_BIN_EXE_flea")).arg("--help").output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert!(String::from_utf8(output.stdout).unwrap().contains("flea mcp [--pid PID] [--read-only]"));
}

#[test]
fn cli_routes_headless_stdio_with_json_only() {
    let runtime = Runtime::new();
    let mut client = Client::uninitialized(&runtime, &[]);
    client.send(r#"{"jsonrpc":"2.0","id":"mcp","method":"ping"}"#);
    let response = client.reply();
    assert_eq!(
        response.get("jsonrpc").and_then(Json::as_str),
        Some(rpc::VERSION)
    );
    assert_eq!(response.get("id").and_then(Json::as_str), Some("mcp"));
    assert_eq!(response.get("result"), Some(&Json::Obj(Vec::new())));
    client.finish();
}

#[test]
fn cli_help_and_invalid_flags_use_the_expected_streams() {
    for help in ["--help", "-h"] {
        let output = cli().arg(help).output().unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        assert!(std::str::from_utf8(&output.stdout)
            .unwrap()
            .contains("Usage: flea mcp"));
    }
    for args in [&["--backend"][..], &["--pid"][..], &["--pid", "0"][..]] {
        let output = cli().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(std::str::from_utf8(&output.stderr)
            .unwrap()
            .starts_with("flea mcp: "));
    }
}

#[test]
fn discovers_live_windows_and_reports_ambiguous_targets() {
    let runtime = Runtime::new();
    let mut inactive = runtime.inactive_socket();
    let mut client = Client::start(&runtime, &[]);
    assert!(
        client.windows().is_empty(),
        "unresponsive socket was listed"
    );
    drop(inactive.listener.take());
    assert!(client.windows().is_empty(), "stale socket was listed");
    assert_eq!(
        client.error("flea_capabilities", "{}").get("code"),
        Some(&text("NO_WINDOW"))
    );

    let first = MockWindow::start(&runtime.0);
    assert_eq!(client.windows(), vec![pid(first.pid())]);
    assert_eq!(
        client.payload("flea_capabilities", "{}").get("pid"),
        Some(&pid(first.pid()))
    );

    let second = MockWindow::start(&runtime.0);
    let mut expected = [first.pid(), second.pid()];
    expected.sort_unstable();
    let expected = expected.into_iter().map(pid).collect::<Vec<_>>();
    assert_eq!(client.windows(), expected);
    let ambiguous = client.error("flea_capabilities", "{}");
    assert_eq!(ambiguous.get("code"), Some(&text("AMBIGUOUS_WINDOW")));
    assert_eq!(ambiguous.get("pids"), Some(&Json::Arr(expected)));

    drop(first);
    assert_eq!(client.windows(), vec![pid(second.pid())]);
    assert_eq!(
        client.payload("flea_capabilities", "{}").get("pid"),
        Some(&pid(second.pid()))
    );
    client.finish();
}

#[test]
fn forwards_typed_tools_on_the_same_connection_and_reconnects() {
    let runtime = Runtime::new();
    let window = MockWindow::start(&runtime.0);
    let mut client = Client::start(&runtime, &[]);
    let caps = client.payload("flea_capabilities", "{}");
    let connection = caps
        .get("connection")
        .filter(|value| matches!(value, Json::Num(_)))
        .expect("numeric initial connection ID");
    let diff = r#"{"since_revision":17,"surfaces":["pane.0"],"row_limit":10}"#;
    let stale = client.error("flea_snapshot", diff);
    assert_eq!(
        stale.get("code"),
        Some(&Json::Num(rpc::STALE_REVISION.to_string()))
    );
    assert_eq!(
        stale.get("message"),
        Some(&text("No snapshot on this connection"))
    );
    assert_eq!(
        stale.get("data").unwrap().get("revision"),
        Some(&Json::Num("17".into()))
    );

    let snapshot = r#"{"include_closed":false,"surfaces":["pane.0"],"row_limit":25}"#;
    let payload = client.payload("flea_snapshot", snapshot);
    assert_eq!(payload.get("params"), Some(&parse(snapshot)));
    assert_eq!(payload.get("revision"), Some(&Json::Num("17".into())));
    assert_forwarded(
        &mut client,
        "flea_snapshot",
        "agent.diff",
        diff,
        diff,
        connection,
    );
    let query = r#"{"within":"pane.0","text":"a\nb","from":1,"limit":8}"#;
    assert_forwarded(
        &mut client,
        "flea_query",
        "agent.query",
        query,
        query,
        connection,
    );
    assert_forwarded(
        &mut client,
        "flea_wait",
        "agent.wait",
        r#"{"revision_gt":16,"presented_frame_gt":8,"settled":true,"timeout_ms":999999}"#,
        r#"{"revision_gt":16,"presented_frame_gt":8,"settled":true,"timeout_ms":30000}"#,
        connection,
    );
    assert_forwarded(
        &mut client,
        "flea_wait",
        "agent.wait",
        r#"{"surface_open":"pane.0","timeout_ms":0}"#,
        r#"{"surface_open":"pane.0","timeout_ms":10}"#,
        connection,
    );

    for (tool, args) in [
        ("flea_query", r#"{"limit":0}"#),
        ("flea_query", r#"{"offset":1}"#),
        ("flea_wait", r#"{"timeout_ms":100}"#),
        (
            "flea_snapshot",
            r#"{"include_closed":true,"since_revision":17}"#,
        ),
    ] {
        assert_eq!(
            client.error(tool, args).get("code"),
            Some(&text("INVALID_ARGUMENTS"))
        );
    }

    let closing = client.payload("flea_query", r#"{"text":"close_after_reply"}"#);
    assert_eq!(closing.get("connection"), Some(connection));
    let after = client.payload("flea_capabilities", "{}");
    assert_eq!(after.get("pid"), Some(&pid(window.pid())));
    let replacement = after
        .get("connection")
        .filter(|value| matches!(value, Json::Num(_)))
        .expect("numeric replacement connection ID");
    assert_ne!(replacement, connection);
    client.finish();
}

#[test]
fn pinned_target_is_the_default_and_explicit_pid_wins() {
    let runtime = Runtime::new();
    let pinned = MockWindow::start(&runtime.0);
    let other = MockWindow::start(&runtime.0);
    let mut client = Client::start(
        &runtime,
        &["--pid", &pinned.pid().to_string(), "--read-only"],
    );
    let listed = client.payload("flea_windows", "{}");
    assert_eq!(listed.get("pinned_pid"), Some(&pid(pinned.pid())));
    assert_eq!(listed.get("windows").unwrap().as_array().unwrap().len(), 2);
    assert_eq!(
        client.payload("flea_capabilities", "{}").get("pid"),
        Some(&pid(pinned.pid()))
    );
    let arguments = format!(r#"{{"pid":{}}}"#, other.pid());
    assert_eq!(
        client.payload("flea_capabilities", &arguments).get("pid"),
        Some(&pid(other.pid()))
    );
    assert_eq!(
        client.error("flea_act", "{}").get("code"),
        Some(&text("TIER_DISABLED"))
    );
    drop(pinned);
    assert_eq!(
        client.error("flea_capabilities", "{}").get("code"),
        Some(&text("NO_WINDOW"))
    );
    client.finish();
}

fn assert_forwarded(
    client: &mut Client,
    tool: &str,
    method: &str,
    args: &str,
    params: &str,
    connection: &Json,
) {
    let payload = client.payload(tool, args);
    assert_eq!(payload.get("method"), Some(&text(method)));
    assert_eq!(payload.get("params"), Some(&parse(params)));
    assert_eq!(payload.get("connection"), Some(connection));
}

// Sample input: {"pid":42}
fn parse(text: &str) -> Json {
    jsondoc::parse(text).unwrap()
}

fn text(value: &str) -> Json {
    Json::Str(value.into())
}

fn pid(value: u32) -> Json {
    Json::Num(value.to_string())
}

#[test]
fn picker_and_overloaded_endpoints_are_listed_and_selectable() {
    let runtime = Runtime::new();
    let picker = MockWindow::start_with(&runtime.0, MockMode::Picker);
    let busy = MockWindow::start_with(&runtime.0, MockMode::Overloaded);
    let mut client = Client::start(&runtime, &[]);
    let mut expected = [
        (
            picker.pid(),
            Json::Obj(vec![
                ("pid".into(), pid(picker.pid())),
                ("role".into(), text("picker")),
            ]),
        ),
        (busy.pid(), Json::Obj(vec![("pid".into(), pid(busy.pid()))])),
    ];
    expected.sort_unstable_by_key(|(id, _)| *id);
    let listed = client.payload("flea_windows", "{}");
    assert_eq!(
        listed.get("windows").unwrap().as_array().unwrap(),
        expected.map(|(_, value)| value)
    );

    let ambiguous = client.error("flea_capabilities", "{}");
    assert_eq!(ambiguous.get("code"), Some(&text("AMBIGUOUS_WINDOW")));
    let args = format!(r#"{{"pid":{}}}"#, picker.pid());
    let selected = client.payload("flea_capabilities", &args);
    assert_eq!(selected.get("pid"), Some(&pid(picker.pid())));
    assert_eq!(selected.get("role"), Some(&text("picker")));

    drop(picker);
    let selected = client.error("flea_capabilities", "{}");
    assert_eq!(
        selected.get("code"),
        Some(&Json::Num(rpc::OVERLOADED.to_string()))
    );
    client.finish();
}
