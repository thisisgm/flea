use super::{object, stdio, Options};
use crate::ipc::agent_wire as rpc;
use crate::jsondoc::{self, Json};
use std::io::{self, BufReader, Read};

fn serve(input: &[u8], options: Options) -> Vec<u8> {
    let mut output = Vec::new();
    stdio::serve(input, &mut output, options).unwrap();
    output
}

fn messages(output: &[u8]) -> Vec<Json> {
    std::str::from_utf8(output)
        .unwrap()
        .lines()
        .map(parse)
        .collect()
}

// Sample input: {"jsonrpc":"2.0","id":1,"result":{}}
fn parse(text: &str) -> Json {
    jsondoc::parse(text).unwrap()
}

fn error_code(value: &Json) -> &Json {
    value.get("error").unwrap().get("code").unwrap()
}

#[test]
fn initialize_negotiates_versions_and_advertises_tools() {
    for (requested, expected) in [
        ("2024-11-05", "2024-11-05"),
        ("2025-03-26", "2025-03-26"),
        ("2030-01-01", "2025-03-26"),
    ] {
        let input = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{{\"protocolVersion\":\"{requested}\"}}}}\n"
        );
        let output = serve(input.as_bytes(), Options::default());
        let reply = messages(&output);
        let expected = parse(&format!(
            "{{\"protocolVersion\":\"{expected}\",\"capabilities\":{{\"tools\":{{}}}},\"serverInfo\":{{\"name\":\"flea\",\"version\":\"{}\"}}}}",
            env!("CARGO_PKG_VERSION")
        ));
        assert_eq!(reply[0].get("result"), Some(&expected));
    }
}

#[test]
fn notifications_emit_no_bytes() {
    let output = serve(
        br#"{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":3}}
{"jsonrpc":"2.0","method":"ping"}
[{"jsonrpc":"2.0","method":"notifications/initialized"}]
"#,
        Options::default(),
    );
    assert!(output.is_empty());
}

#[test]
fn preserves_ids_and_recovers_after_bad_frames() {
    let output = serve(
        br#"{broken
{"jsonrpc":"2.0","id":9007199254740993,"method":"ping"}
{"jsonrpc":"2.0","id":"test\nkey","method":"does/not/exist"}
{"jsonrpc":"2.0","id":null,"method":"ping"}
{"jsonrpc":"2.0","id":-9,"method":"tools/call","params":[]}
{"jsonrpc":"2.0","id":"unknown","method":"tools/call","params":{"name":"missing"}}
{"jsonrpc":"2.0","id":7,"method":"ping","params":false}
"#,
        Options::default(),
    );
    let reply = messages(&output);
    assert_eq!(reply.len(), 7);
    assert_eq!(reply[0].get("id"), Some(&Json::Null));
    assert_eq!(*error_code(&reply[0]), super::number(rpc::PARSE_ERROR));
    assert_eq!(
        reply[1].get("id"),
        Some(&super::number(9_007_199_254_740_993_u64))
    );
    assert_eq!(reply[1].get("result"), Some(&object([])));
    assert_eq!(reply[2].get("id"), Some(&super::string("test\nkey")));
    assert_eq!(*error_code(&reply[2]), super::number(rpc::METHOD_NOT_FOUND));
    assert_eq!(reply[3].get("id"), Some(&Json::Null));
    assert_eq!(reply[3].get("result"), Some(&object([])));
    assert_eq!(reply[4].get("id"), Some(&super::number(-9)));
    for value in &reply[4..] {
        assert_eq!(*error_code(value), super::number(rpc::INVALID_PARAMS));
    }
    assert_eq!(reply[6].get("id"), Some(&super::number(7)));
}

#[test]
fn oversized_line_is_bounded_drained_and_followed_by_ping() {
    let ping = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n";
    let line = io::repeat(b' ')
        .take((stdio::MAX_STDIN_LINE_BYTES * 2) as u64)
        .chain(&b"\n"[..])
        .chain(&ping[..]);
    let mut output = Vec::new();
    stdio::serve(BufReader::new(line), &mut output, Options::default()).unwrap();
    let reply = messages(&output);
    assert_eq!(reply.len(), 2);
    assert_eq!(reply[0].get("id"), Some(&Json::Null));
    assert_eq!(*error_code(&reply[0]), super::number(rpc::INVALID_REQUEST));
    assert_eq!(reply[1].get("result"), Some(&object([])));

    let exact_limit = io::repeat(b' ')
        .take((stdio::MAX_STDIN_LINE_BYTES - ping.len()) as u64)
        .chain(&ping[..]);
    output.clear();
    stdio::serve(BufReader::new(exact_limit), &mut output, Options::default()).unwrap();
    assert_eq!(messages(&output)[0].get("result"), Some(&object([])));
}

#[test]
fn batches_reply_once_and_skip_notifications() {
    let output = serve(
        br#"[{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":1,"method":"ping"},false]
[]
"#,
        Options::default(),
    );
    let reply = messages(&output);
    let batch = reply[0].as_array().unwrap();
    assert_eq!(batch.len(), 2);
    assert_eq!(batch[0].get("result"), Some(&object([])));
    assert_eq!(*error_code(&batch[1]), super::number(rpc::INVALID_REQUEST));
    assert_eq!(*error_code(&reply[1]), super::number(rpc::INVALID_REQUEST));
}

#[test]
fn tool_catalog_uses_exact_backend_parameters_and_mcp_hints() {
    let output = serve(
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n",
        Options::default(),
    );
    let reply = messages(&output);
    let tools = reply[0]
        .get("result")
        .unwrap()
        .get("tools")
        .unwrap()
        .as_array()
        .unwrap();
    for (tool, (name, fields)) in tools.iter().zip([
        ("flea_windows", &[][..]),
        ("flea_capabilities", &["pid"][..]),
        (
            "flea_snapshot",
            &[
                "pid",
                "surfaces",
                "include_closed",
                "row_limit",
                "since_revision",
            ][..],
        ),
        (
            "flea_query",
            &["pid", "surface", "within", "text", "from", "limit"][..],
        ),
        (
            "flea_wait",
            &[
                "pid",
                "timeout_ms",
                "revision_gt",
                "presented_frame_gt",
                "settled",
                "idle",
                "listing_settled",
                "surface_open",
                "surface_closed",
                "path_eq",
            ][..],
        ),
        ("flea_act", &[][..]),
    ]) {
        assert_eq!(tool.get("name").and_then(Json::as_str), Some(name));
        let schema = tool.get("inputSchema").unwrap();
        let props = schema.get("properties").unwrap().as_object().unwrap();
        assert_eq!(
            props
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            fields
        );
        let hints = tool.get("annotations").unwrap();
        let action = name == "flea_act";
        for (key, expected) in [
            ("readOnlyHint", !action),
            ("destructiveHint", action),
            ("idempotentHint", !action),
            ("openWorldHint", false),
        ] {
            assert_eq!(hints.get(key), Some(&Json::Bool(expected)));
        }
    }
    assert_eq!(tools.len(), 6);
}

#[test]
fn actions_fail_closed_in_both_modes() {
    for arguments in [&[][..], &["--read-only"][..]] {
        let options = Options::parse(
            &arguments
                .iter()
                .map(|arg| (*arg).into())
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let output = serve(
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"flea_act\",\"arguments\":{\"action\":\"pane.open\"}}}\n",
            options,
        );
        let reply = messages(&output);
        let result = reply[0].get("result").unwrap();
        assert_eq!(result.get("isError"), Some(&Json::Bool(true)));
        let text = result.get("content").unwrap().as_array().unwrap()[0]
            .get("text")
            .unwrap();
        let fault = parse(text.as_str().unwrap());
        assert_eq!(
            fault.get("code").and_then(Json::as_str),
            Some("TIER_DISABLED")
        );
        let message = fault.get("message").unwrap().as_str().unwrap();
        assert_eq!(message.contains("--read-only"), !arguments.is_empty());
    }
}

#[test]
fn cli_options_reject_invalid_process_ids_and_unknown_flags() {
    for arguments in [
        &["--pid"][..],
        &["--pid", "0"][..],
        &["--pid", "-1"][..],
        &["--pid", "2147483648"][..],
        &["--pid", "abc"][..],
        &["--pid", "9", "--pid", "8"][..],
        &["--unknown"][..],
    ] {
        let arguments = arguments
            .iter()
            .map(|text| (*text).into())
            .collect::<Vec<_>>();
        assert!(Options::parse(&arguments).is_err());
    }
    let parsed = Options::parse(&["--pid".into(), "42".into(), "--read-only".into()]).unwrap();
    assert_eq!(parsed.pid, Some(42));
    assert!(parsed.read_only);
}
