use super::{object, stdio, Options};
use crate::ipc::agent_wire as rpc;
use crate::jsondoc::{self, Json};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

#[path = "tests/catalog.rs"]
mod catalog;

#[path = "tests/output.rs"]
mod output;

const INIT: &[u8] = b"{\"jsonrpc\":\"2.0\",\"id\":0,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-03-26\",\"capabilities\":{},\"clientInfo\":{\"name\":\"test\",\"version\":\"1\"}}}\n";

fn serve(input: &[u8], options: Options) -> Vec<u8> {
    let mut output = Vec::new();
    stdio::serve(input, &mut output, options, None).unwrap();
    output
}

fn initialized(input: &[u8], options: Options) -> Vec<Json> {
    let mut output = Vec::new();
    stdio::serve(INIT.chain(input), &mut output, options, None).unwrap();
    let mut replies = messages(&output).into_iter();
    assert!(replies.next().unwrap().get("result").is_some());
    replies.collect()
}

// Sample input: b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n".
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
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{{\"protocolVersion\":\"{requested}\",\"capabilities\":{{}},\"clientInfo\":{{\"name\":\"test\",\"version\":\"1\"}}}}}}\n"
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
    let reply = initialized(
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
    const READ_CHUNK: usize = 4096;
    let flushed = AtomicBool::new(false);
    let input = GatedRead {
        inner: line,
        flushed: &flushed,
        before_flush: stdio::MAX_STDIN_LINE_BYTES + READ_CHUNK,
    };
    let mut output = Vec::new();
    let writer = ObservedOutput {
        bytes: &mut output,
        flushed: &flushed,
    };
    stdio::serve(
        BufReader::with_capacity(READ_CHUNK, input),
        writer,
        Options::default(),
        None,
    )
    .unwrap();
    assert!(flushed.load(Ordering::Relaxed));
    let reply = messages(&output);
    assert_eq!(reply.len(), 2);
    assert_eq!(reply[0].get("id"), Some(&Json::Null));
    assert_eq!(*error_code(&reply[0]), super::number(rpc::INVALID_REQUEST));
    assert_eq!(reply[1].get("result"), Some(&object([])));

    let exact_limit = io::repeat(b' ')
        .take((stdio::MAX_STDIN_LINE_BYTES - ping.len()) as u64)
        .chain(&ping[..]);
    output.clear();
    stdio::serve(
        BufReader::new(exact_limit),
        &mut output,
        Options::default(),
        None,
    )
    .unwrap();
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
fn actions_fail_closed_in_both_modes() {
    const TOOL: &[u8] = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"flea_act\",\"arguments\":{\"action\":\"pane.open\"}}}\n";
    const REPLY_TIMEOUT: Duration = Duration::from_secs(2);
    for arguments in [&[][..], &["--read-only"][..]] {
        let options = Options::parse(
            &arguments
                .iter()
                .map(|arg| (*arg).into())
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let (server, client) = UnixStream::pair().unwrap();
        let reply = thread::scope(|scope| {
            let output = server.try_clone().unwrap();
            let worker =
                scope.spawn(move || stdio::serve(BufReader::new(server), output, options, None));
            let mut client = BufReader::new(client);
            client
                .get_ref()
                .set_read_timeout(Some(REPLY_TIMEOUT))
                .unwrap();
            client.get_mut().write_all(INIT).unwrap();
            client.get_mut().write_all(TOOL).unwrap();
            let mut line = String::new();
            client.read_line(&mut line).unwrap();
            line.clear();
            client.read_line(&mut line).unwrap();
            drop(client);
            worker.join().unwrap().unwrap();
            parse(&line)
        });
        let result = reply.get("result").unwrap();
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

#[test]
fn unknown_notification_method_with_id_gets_method_not_found() {
    let line = br#"{"jsonrpc":"2.0","id":7,"method":"notifications/unknown"}
"#;
    let reply = initialized(line, Options::default());
    assert_eq!(reply.len(), 1);
    let expected =
        parse(r#"{"jsonrpc":"2.0","id":7,"error":{"code":-32601,"message":"Method not found"}}"#);
    assert_eq!(reply[0], expected);

    let replies = initialized(
        br#"[{"jsonrpc":"2.0","id":7,"method":"notifications/unknown"},{"jsonrpc":"2.0","method":"notifications/unknown"},{"jsonrpc":"2.0","id":8,"method":"ping"}]
"#,
        Options::default(),
    );
    assert_eq!(replies.len(), 1);
    assert_eq!(
        replies[0].as_array().unwrap(),
        &[expected, parse(r#"{"jsonrpc":"2.0","id":8,"result":{}}"#)]
    );
}

#[test]
fn initialize_rejects_missing_or_malformed_required_fields() {
    for params in [
        "[]",
        "{}",
        r#"{"capabilities":{},"clientInfo":{"name":"test","version":"1"}}"#,
        r#"{"protocolVersion":7,"capabilities":{},"clientInfo":{"name":"test","version":"1"}}"#,
        r#"{"protocolVersion":"2025-03-26","clientInfo":{"name":"test","version":"1"}}"#,
        r#"{"protocolVersion":"2025-03-26","capabilities":false,"clientInfo":{"name":"test","version":"1"}}"#,
        r#"{"protocolVersion":"2025-03-26","capabilities":{}}"#,
        r#"{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":[]}"#,
        r#"{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"version":"1"}}"#,
        r#"{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":true,"version":"1"}}"#,
        r#"{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test"}}"#,
        r#"{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":1}}"#,
    ] {
        let input = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{params}}}\n"
        );
        let output = serve(input.as_bytes(), Options::default());
        assert_eq!(
            *error_code(&messages(&output)[0]),
            super::number(rpc::INVALID_PARAMS),
            "{params}"
        );
    }
    let missing = serve(
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"}\n",
        Options::default(),
    );
    assert_eq!(
        *error_code(&messages(&missing)[0]),
        super::number(rpc::INVALID_PARAMS)
    );
}

#[test]
fn initialization_gates_tools_and_can_only_succeed_once() {
    let input = br#"{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":1,"method":"tools/list"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"flea_act"}}
{"jsonrpc":"2.0","id":3,"method":"ping"}
{"jsonrpc":"2.0","id":4,"method":"initialize","params":{}}
"#;
    let suffix = br#"{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":5,"method":"tools/list"}
"#;
    let input = [input.as_slice(), INIT, INIT, suffix].concat();
    let output = serve(&input, Options::default());
    let replies = messages(&output);
    assert_eq!(replies.len(), 7);
    for (index, code) in [
        (0, rpc::INVALID_REQUEST),
        (1, rpc::INVALID_REQUEST),
        (3, rpc::INVALID_PARAMS),
        (5, rpc::INVALID_REQUEST),
    ] {
        assert_eq!(*error_code(&replies[index]), super::number(code));
    }
    assert_eq!(replies[2].get("result"), Some(&object([])));
    assert!(replies[4].get("result").is_some());
    assert!(replies[6].get("result").unwrap().get("tools").is_some());
}

struct GatedRead<'a, R> {
    inner: R,
    flushed: &'a AtomicBool,
    before_flush: usize,
}

impl<R: Read> Read for GatedRead<'_, R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if self.flushed.load(Ordering::Relaxed) {
            return self.inner.read(bytes);
        }
        assert!(
            self.before_flush > 0,
            "drained the oversized line before replying"
        );
        let limit = bytes.len().min(self.before_flush);
        let size = self.inner.read(&mut bytes[..limit])?;
        self.before_flush -= size;
        Ok(size)
    }
}

struct ObservedOutput<'a> {
    bytes: &'a mut Vec<u8>,
    flushed: &'a AtomicBool,
}

impl Write for ObservedOutput<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.flushed.load(Ordering::Relaxed) {
            let replies = messages(self.bytes);
            assert_eq!(replies.len(), 1);
            assert_eq!(
                *error_code(&replies[0]),
                super::number(rpc::INVALID_REQUEST)
            );
            self.flushed.store(true, Ordering::Relaxed);
        }
        Ok(())
    }
}
