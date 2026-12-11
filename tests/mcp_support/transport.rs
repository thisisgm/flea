use super::{
    client::{self, expect_id, tool_result, Client},
    mock::{MockWindow, Runtime},
    parse, pid, text,
};
use flea::ipc::agent_wire as rpc;
use flea::jsondoc::Json;
use std::time::{Duration, Instant};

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
    let id = client.request("initialize", client::INITIALIZE_PARAMS);
    let reply = client.reply();
    expect_id(&reply, id);
    assert!(reply.get("result").is_some());

    let id = client.request("initialize", client::INITIALIZE_PARAMS);
    assert_rpc_error(&client.reply(), id, rpc::INVALID_REQUEST);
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
    let error = client.error(
        "flea_wait",
        r#"{"path_eq":"close_during_wait","timeout_ms":1000}"#,
    );
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(error.get("code"), Some(&text("IPC_ERROR")));
    let prefix = format!("agent.wait on pid {}: ", window.pid());
    assert!(error
        .get("message")
        .unwrap()
        .as_str()
        .unwrap()
        .starts_with(&prefix));

    let next = client.payload("flea_capabilities", "{}");
    assert_eq!(next.get("connection"), Some(&pid(1)));
    client.finish();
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
    assert_rpc_error(&client.reply(), busy_id, rpc::OVERLOADED);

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

fn assert_rpc_error(reply: &Json, id: u64, code: i32) {
    expect_id(reply, id);
    assert_eq!(
        reply.get("error").unwrap().get("code"),
        Some(&Json::Num(code.to_string()))
    );
}
