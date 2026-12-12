use super::{
    client::{self, expect_id, tool_result, Client},
    mock::{MockWindow, Runtime, DELAY_SNAPSHOT_ROW_LIMIT, LATE_DISCONNECT},
    parse, pid, text,
};
use flea::ipc::agent_wire as rpc;
use flea::jsondoc::Json;
use std::io;
use std::process::Command;
use std::time::{Duration, Instant};

const PARTIAL_REPLY_EXPECTED_MIN: Duration = Duration::from_millis(4_500);
const PARTIAL_REPLY_EXPECTED_MAX: Duration = Duration::from_millis(6_000);
const EOF_SHUTDOWN_LIMIT: Duration = Duration::from_secs(2);

#[test]
fn initialize_rejects_out_of_order_and_malformed_requests_over_stdio() {
    let runtime = Runtime::new();
    let mut client = Client::uninitialized(&runtime, &[]);
    for (method, params, code) in [
        ("tools/list", "{}", rpc::INVALID_REQUEST),
        ("tools/call", r#"{"name":"flea_act"}"#, rpc::INVALID_REQUEST),
        (
            "initialize",
            r#"{"protocolVersion":"2025-03-26","capabilities":false,"clientInfo":7}"#,
            rpc::INVALID_PARAMS,
        ),
    ] {
        let id = client.request(method, params);
        assert_rpc_error(&client.reply(), id, code);
    }
    client.send(&format!(
        concat!(
            r#"[{{"jsonrpc":"2.0","id":40,"method":"initialize","params":{}}},"#,
            r#"{{"jsonrpc":"2.0","id":41,"method":"tools/call","params":{{"name":"flea_act"}}}}]"#
        ),
        client::INITIALIZE_PARAMS
    ));
    let batch = client.reply();
    let replies = batch.as_array().unwrap();
    assert_eq!(replies.len(), 2);
    assert_rpc_error(&replies[0], 40, rpc::INVALID_REQUEST);
    assert_rpc_error(&replies[1], 41, rpc::INVALID_REQUEST);

    let id = client.request("initialize", client::INITIALIZE_PARAMS);
    let reply = client.reply();
    expect_id(&reply, id);
    assert!(reply.get("result").is_some());

    let id = client.request("initialize", client::INITIALIZE_PARAMS);
    assert_rpc_error(&client.reply(), id, rpc::INVALID_REQUEST);
    client.finish();
}

#[test]
fn wait_reconnects_after_the_cached_window_socket_closes_idle() {
    let runtime = Runtime::new();
    let window = MockWindow::start(&runtime.0);
    let mut client = Client::start(&runtime, &["--pid", &window.pid().to_string()]);
    let closing = client.payload("flea_query", r#"{"text":"close_after_reply"}"#);
    window.expect_idle_disconnect();

    let wait = client.payload("flea_wait", r#"{"revision_gt":16}"#);
    assert_eq!(wait.get("method"), Some(&text("agent.wait")));
    assert_ne!(wait.get("connection"), closing.get("connection"));
    let status = client.payload("flea_capabilities", "{}");
    assert_eq!(
        status.get("wait_connections"),
        Some(&Json::Arr(vec![pid(1)]))
    );
    client.finish();
}

#[test]
fn late_wait_disconnect_fails_with_context_without_replaying() {
    let runtime = Runtime::new();
    let window = MockWindow::start(&runtime.0);
    let mut client = Client::start(&runtime, &["--pid", &window.pid().to_string()]);
    let first = client.payload("flea_capabilities", "{}");
    assert_eq!(first.get("connection"), Some(&pid(0)));

    let start = Instant::now();
    let id = client.send_tool(
        "flea_wait",
        r#"{"path_eq":"close_during_wait","timeout_ms":1000}"#,
    );
    window.expect_wait();
    let error = wait_error(&mut client, id);
    let elapsed = start.elapsed();
    assert!(
        (LATE_DISCONNECT..Duration::from_secs(5)).contains(&elapsed),
        "{elapsed:?}"
    );
    window.expect_wait_disconnect();
    assert_eq!(
        error,
        format!("agent.wait on pid {}: Window IPC closed", window.pid())
    );

    let next = client.payload("flea_capabilities", "{}");
    assert_eq!(next.get("connection"), Some(&pid(1)));
    assert_eq!(next.get("wait_connections"), Some(&Json::Arr(vec![pid(0)])));
    client.finish();
}

#[test]
fn stdin_eof_delivers_action_reply_after_initialize() {
    let runtime = Runtime::new();
    let mut client = Client::uninitialized(&runtime, &[]);
    let initialize = client.request("initialize", client::INITIALIZE_PARAMS);
    let action = client.send_tool("flea_act", r#"{"action":"pane.open"}"#);
    client.close_stdin();

    let reply = client.reply();
    expect_id(&reply, initialize);
    assert!(reply.get("result").is_some());
    let reply = client.reply();
    expect_id(&reply, action);
    let (failed, payload) = tool_result(&reply);
    assert!(failed);
    assert_eq!(payload.get("code"), Some(&text("TIER_DISABLED")));
    client.finish();
}

#[test]
fn stdin_eof_delivers_complete_ping_and_snapshot_batch() {
    let runtime = Runtime::new();
    let _window = MockWindow::start(&runtime.0);
    let mut client = Client::start(&runtime, &[]);
    client.send(concat!(
        r#"[{"jsonrpc":"2.0","id":10,"method":"ping"},"#,
        r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"flea_snapshot"}}]"#,
    ));
    client.close_stdin();

    let reply = client.reply();
    let [ping, snapshot] = reply.as_array().unwrap() else {
        panic!("Expected both batch replies: {reply:?}");
    };
    expect_id(ping, 10);
    assert!(ping.get("result").is_some());
    expect_id(snapshot, 11);
    let (failed, payload) = tool_result(snapshot);
    assert!(!failed, "{payload:?}");
    assert_eq!(payload.get("revision"), Some(&pid(17)));
    client.finish();
}

#[test]
fn stdin_eof_preserves_active_snapshot_socket() {
    let runtime = Runtime::new();
    let window = MockWindow::start(&runtime.0);
    let mut client = Client::start(&runtime, &["--pid", &window.pid().to_string()]);
    client.payload("flea_wait", r#"{"revision_gt":16}"#);
    let args = format!(r#"{{"row_limit":{DELAY_SNAPSHOT_ROW_LIMIT}}}"#);
    let id = client.send_tool("flea_snapshot", &args);
    window.expect_snapshot();
    client.close_stdin();

    let reply = client.reply();
    expect_id(&reply, id);
    let (failed, payload) = tool_result(&reply);
    assert!(!failed, "{payload:?}");
    assert_eq!(payload.get("revision"), Some(&pid(17)));
    client.finish();
}

#[test]
fn stdin_eof_disconnects_active_wait_and_discards_queued_waits() {
    let runtime = Runtime::new();
    let window = MockWindow::start(&runtime.0);
    let flags = ["--pid", &window.pid().to_string()];
    let mut client = Client::start(&runtime, &flags);
    client.send_tool(
        "flea_wait",
        r#"{"path_eq":"await_disconnect","timeout_ms":30000}"#,
    );
    window.expect_wait();

    const QUEUED_WAITS: usize = 2;
    for _ in 0..QUEUED_WAITS {
        client.send_tool("flea_wait", r#"{"revision_gt":16,"timeout_ms":30000}"#);
    }
    let barrier = client.request("ping", "{}");
    expect_id(&client.reply(), barrier);

    let started = Instant::now();
    client.finish();
    assert!(
        started.elapsed() < EOF_SHUTDOWN_LIMIT,
        "{:?}",
        started.elapsed()
    );
    window.expect_wait_disconnect();

    let mut observer = Client::start(&runtime, &flags);
    let status = observer.payload("flea_capabilities", "{}");
    assert_eq!(status.get("connection"), Some(&pid(1)));
    assert_eq!(
        status.get("wait_connections"),
        Some(&Json::Arr(vec![pid(0)]))
    );
    observer.finish();
}

#[test]
fn stdin_eof_completes_mixed_batch_with_a_cancelled_wait() {
    let runtime = Runtime::new();
    let window = MockWindow::start(&runtime.0);
    let mut client = Client::start(&runtime, &["--pid", &window.pid().to_string()]);
    client.send(concat!(
        r#"[{"jsonrpc":"2.0","id":10,"method":"ping"},"#,
        r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"flea_wait","arguments":{"path_eq":"await_disconnect"}}},"#,
        r#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"flea_capabilities"}}]"#,
    ));
    window.expect_wait();
    client.close_stdin();

    let reply = client.reply();
    let [ping, wait, capabilities] = reply.as_array().unwrap() else {
        panic!("Expected all batch replies: {reply:?}");
    };
    expect_id(ping, 10);
    assert!(ping.get("result").is_some());
    expect_id(wait, 11);
    let (failed, payload) = tool_result(wait);
    assert!(failed);
    assert_eq!(payload.get("code"), Some(&text("IPC_ERROR")));
    assert_eq!(
        payload.get("message"),
        Some(&text("Wait cancelled because MCP stdin closed"))
    );
    expect_id(capabilities, 12);
    let (failed, payload) = tool_result(capabilities);
    assert!(!failed, "{payload:?}");
    assert_eq!(payload.get("connection"), Some(&pid(1)));
    client.finish();
    window.expect_wait_disconnect();
}

#[test]
fn partial_wait_reply_expires_at_the_shared_deadline() {
    let runtime = Runtime::new();
    let window = MockWindow::start(&runtime.0);
    let mut client = Client::start(&runtime, &["--pid", &window.pid().to_string()]);
    assert_eq!(
        client.payload("flea_capabilities", "{}").get("connection"),
        Some(&pid(0))
    );

    let start = Instant::now();
    let id = client.send_tool(
        "flea_wait",
        r#"{"path_eq":"partial_reply","timeout_ms":500}"#,
    );
    window.expect_wait();
    let error = wait_error(&mut client, id);
    let elapsed = start.elapsed();
    assert!(
        (PARTIAL_REPLY_EXPECTED_MIN..PARTIAL_REPLY_EXPECTED_MAX).contains(&elapsed),
        "{elapsed:?}"
    );
    window.expect_partial_reply();

    let prefix = format!("agent.wait on pid {}: ", window.pid());
    let cause = error.strip_prefix(&prefix).expect(&error);
    let socket_timeout = io::Error::from_raw_os_error(libc::EAGAIN).to_string();
    assert!(
        cause == socket_timeout || cause == "Window IPC timed out",
        "{error}"
    );
    client.finish();
}

#[test]
fn mixed_batch_combines_ping_and_tool_replies_and_ignores_notification() {
    let runtime = Runtime::new();
    let mut client = Client::start(&runtime, &[]);
    client.send(concat!(
        r#"[{"jsonrpc":"2.0","id":40,"method":"ping"},"#,
        r#"{"jsonrpc":"2.0","id":41,"method":"tools/call","params":{"name":"flea_act"}},"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}]"#
    ));
    let batch = client.reply();
    let replies = batch.as_array().unwrap();
    assert_eq!(replies.len(), 2);
    expect_id(&replies[0], 40);
    assert_eq!(replies[0].get("result"), Some(&Json::Obj(Vec::new())));
    expect_id(&replies[1], 41);
    let (failed, payload) = tool_result(&replies[1]);
    assert!(failed, "{payload:?}");
    assert_eq!(payload.get("code"), Some(&text("TIER_DISABLED")));
    client.finish();
}

#[test]
fn closed_stdout_exits_while_stdin_stays_open() {
    const PROBE: &str = "FLEA_TEST_MCP_CLOSED_STDOUT";
    const PROBE_OK: &str = "CLOSED_STDOUT_PROBE_OK";
    if std::env::var_os(PROBE).is_none() {
        // A concurrent fork can keep a copy of the stdout reader until it execs.
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "transport::closed_stdout_exits_while_stdin_stays_open",
                "--nocapture",
            ])
            .env(PROBE, "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stderr.lines().any(|line| line == PROBE_OK),
            "Closed stdout probe did not complete ({})\n{}{stderr}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
        );
        return;
    }

    let runtime = Runtime::new();
    let mut client = Client::start(&runtime, &[]);
    client.close_stdout();
    client.send_tool("flea_act", "{}");
    client.expect_exit_with_open_stdin(Duration::from_secs(2));
    eprintln!("{PROBE_OK}");
}

#[test]
fn ping_and_queue_backpressure_work_during_a_wait_with_reply_slack() {
    let runtime = Runtime::new();
    let window = MockWindow::start(&runtime.0);
    let mut client = Client::start(&runtime, &["--pid", &window.pid().to_string()]);
    let wait_id = client.send_tool("flea_wait", r#"{"path_eq":"delay_reply"}"#);
    window.expect_wait();

    let ping_id = client.request("ping", "{}");
    let ping = client.reply();
    expect_id(&ping, ping_id);
    assert_eq!(ping.get("result"), Some(&Json::Obj(Vec::new())));

    const QUEUED_CALLS: u64 = 16;
    const FIRST_BATCH_ID: u64 = 100;
    let batch = (FIRST_BATCH_ID..FIRST_BATCH_ID + QUEUED_CALLS)
        .map(|id| format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"flea_act"}}}}"#))
        .collect::<Vec<_>>()
        .join(",");
    client.send(&format!("[{batch}]"));
    let busy_id = client.send_tool("flea_act", "{}");
    const DOCUMENTED_OVERLOADED_CODE: i32 = -32000;
    assert_rpc_error(&client.reply(), busy_id, DOCUMENTED_OVERLOADED_CODE);

    let wait = client.reply();
    expect_id(&wait, wait_id);
    let (failed, wait) = tool_result(&wait);
    assert!(!failed, "{wait:?}");
    assert_eq!(wait.get("method"), Some(&text("agent.wait")));
    assert_eq!(
        wait.get("params"),
        Some(&parse(r#"{"path_eq":"delay_reply"}"#))
    );

    let batch = client.reply();
    let replies = batch.as_array().unwrap();
    assert_eq!(replies.len() as u64, QUEUED_CALLS);
    for (id, reply) in (FIRST_BATCH_ID..).zip(replies) {
        expect_id(reply, id);
        let (failed, payload) = tool_result(reply);
        assert!(failed, "{payload:?}");
        assert_eq!(payload.get("code"), Some(&text("TIER_DISABLED")));
    }
    client.finish();
}

fn wait_error(client: &mut Client, id: u64) -> String {
    let reply = client.reply();
    expect_id(&reply, id);
    let (failed, payload) = tool_result(&reply);
    assert!(failed, "{payload:?}");
    assert_eq!(payload.get("code"), Some(&text("IPC_ERROR")));
    payload.get("message").unwrap().as_str().unwrap().to_owned()
}

fn assert_rpc_error(reply: &Json, id: u64, code: i32) {
    expect_id(reply, id);
    assert_eq!(
        reply.get("error").unwrap().get("code"),
        Some(&Json::Num(code.to_string()))
    );
}
