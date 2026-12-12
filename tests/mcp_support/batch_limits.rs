use super::{
    client::{expect_id, tool_result},
    parse, text, Client, MockWindow, Runtime,
};
use flea::ipc::agent_wire as rpc;
use flea::jsondoc::Json;

#[test]
fn oversized_batch_is_rejected_before_dispatch_and_ping_recovers() {
    const BATCH_LIMIT: usize = 64;
    const WAIT: &str = r#"{"jsonrpc":"2.0","id":90,"method":"tools/call","params":{"name":"flea_wait","arguments":{"revision_gt":16}}}"#;
    const NOTIFICATION: &str = r#"{"jsonrpc":"2.0","method":"ping"}"#;
    let runtime = Runtime::new();
    let window = MockWindow::start(&runtime.0);
    let mut client = Client::start(&runtime, &["--pid", &window.pid().to_string()]);
    let mut items = vec![NOTIFICATION; BATCH_LIMIT];
    items.insert(0, WAIT);
    client.send(&format!("[{}]", items.join(",")));
    assert_eq!(
        client.reply(),
        parse(
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"MCP batch has too many items"}}"#
        )
    );
    assert_ping(&mut client);
    let status = client.payload("flea_capabilities", "{}");
    assert_eq!(status.get("wait_connections"), Some(&Json::Arr(Vec::new())));
    items.pop();
    items[0] = r#"{"jsonrpc":"2.0","id":91,"method":"ping"}"#;
    client.send(&format!("[{}]", items.join(",")));
    let reply = client.reply();
    let [ping] = reply.as_array().unwrap() else {
        panic!("Expected one reply: {reply:?}");
    };
    expect_id(ping, 91);
    assert_eq!(ping.get("result"), Some(&Json::Obj(Vec::new())));
    client.finish();
}

#[test]
fn reply_budget_bounds_overlapping_batches_and_worker_completions() {
    const WAIT_TIMEOUT_MS: u64 = 30_000;
    const LARGE_ID_BYTES: usize = 768 * 1024;
    const COMPLETED_ID_BYTES: usize = 192 * 1024;
    const REFUSED_ID_BYTES: usize = 128 * 1024;
    const HELD_BATCHES: u64 = 5;
    let runtime = Runtime::new();
    let window = MockWindow::start(&runtime.0);
    let mut client = Client::start(&runtime, &["--pid", &window.pid().to_string()]);
    let large_id = "x".repeat(LARGE_ID_BYTES);
    client.send(&format!(
        concat!(
            r#"[{{"jsonrpc":"2.0","id":"{}","method":"tools/call","params":{{"name":"flea_act"}}}},"#,
            r#"{{"jsonrpc":"2.0","id":90,"method":"tools/call","params":{{"name":"flea_wait","arguments":{{"path_eq":"await_disconnect","timeout_ms":{}}}}}}},"#,
            r#"{{"jsonrpc":"2.0","id":"{}","method":"tools/call","params":{{"name":"flea_act"}}}},"#,
            r#"{{"jsonrpc":"2.0","id":91,"method":"tools/call","params":{{"name":"flea_act"}}}},"#,
            r#"{{"jsonrpc":"2.0","id":92,"method":"tools/list"}}]"#,
        ),
        "c".repeat(COMPLETED_ID_BYTES),
        WAIT_TIMEOUT_MS,
        large_id
    ));
    window.expect_wait();

    for index in 0..HELD_BATCHES {
        send_mixed_batch(&mut client, &large_id, index);
    }
    // This batch fits only if the completed reply held behind the wait is left uncharged.
    send_mixed_batch(&mut client, &"r".repeat(REFUSED_ID_BYTES), HELD_BATCHES);
    assert_budget_error(&mut client);
    assert_ping(&mut client);

    // The pending tool reply with the large ID now exceeds the same budget.
    drop(window);
    assert_budget_error(&mut client);
    for index in 0..HELD_BATCHES {
        assert_mixed_reply(&mut client, &large_id, index);
    }

    send_mixed_batch(&mut client, &large_id, HELD_BATCHES);
    assert_mixed_reply(&mut client, &large_id, HELD_BATCHES);
    assert_ping(&mut client);
    client.finish();
}

fn send_mixed_batch(client: &mut Client, large_id: &str, index: u64) {
    client.send(&format!(
        concat!(
            r#"[{{"jsonrpc":"2.0","id":{},"method":"tools/call","params":{{"name":"flea_act"}}}},"#,
            r#"{{"jsonrpc":"2.0","id":"{}","method":"missing"}},"#,
            r#"{{"jsonrpc":"2.0","id":"catalog","method":"tools/list"}}]"#,
        ),
        index, large_id
    ));
}

fn assert_mixed_reply(client: &mut Client, large_id: &str, index: u64) {
    let reply = client.reply();
    let [tool, error, catalog] = reply.as_array().unwrap() else {
        panic!("Expected three batch replies");
    };
    expect_id(tool, index);
    assert_eq!(
        tool_result(tool).1.get("code"),
        Some(&text("TIER_DISABLED"))
    );
    assert!(error.get("id").and_then(Json::as_str) == Some(large_id));
    assert_eq!(
        error.get("error").and_then(|error| error.get("code")),
        Some(&Json::Num(rpc::METHOD_NOT_FOUND.to_string()))
    );
    assert_eq!(catalog.get("id"), Some(&text("catalog")));
    assert!(catalog.get("result").unwrap().get("tools").is_some());
}

fn assert_budget_error(client: &mut Client) {
    let reply = client.reply();
    assert_eq!(
        reply,
        parse(
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32000,"message":"MCP batch reply budget exceeded"}}"#
        )
    );
}

fn assert_ping(client: &mut Client) {
    let id = client.request("ping", "{}");
    let reply = client.reply();
    expect_id(&reply, id);
    assert_eq!(reply.get("result"), Some(&Json::Obj(Vec::new())));
}
