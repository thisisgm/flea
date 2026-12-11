use flea::ipc::agent_wire as rpc;
use flea::jsondoc::{self, Json};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn cli_routes_headless_stdio_with_json_only() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_flea"))
        .arg("mcp")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        r#"{{"jsonrpc":"2.0","id":"mcp","method":"ping"}}"#
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let response = jsondoc::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    assert_eq!(
        response.get("jsonrpc").and_then(Json::as_str),
        Some(rpc::VERSION)
    );
    assert_eq!(response.get("id").and_then(Json::as_str), Some("mcp"));
    assert_eq!(response.get("result"), Some(&Json::Obj(Vec::new())));
}

#[path = "mcp_support/mock.rs"]
mod mock;

use mock::{MockWindow, Runtime};
use std::io::{self, BufRead, BufReader};
use std::process::{Child, ChildStdin, ChildStdout};

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_flea"));
    command
        .arg("mcp")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY");
    command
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
    let connection = caps.get("connection").unwrap();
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

    client.payload("flea_query", r#"{"text":"close_after_reply"}"#);
    let after = client.payload("flea_capabilities", "{}");
    assert_eq!(after.get("pid"), Some(&pid(window.pid())));
    assert_ne!(after.get("connection"), Some(connection));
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

struct Client {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    next_id: u64,
}

impl Client {
    fn start(runtime: &Runtime, flags: &[&str]) -> Self {
        let mut child = cli()
            .args(flags)
            .env("XDG_RUNTIME_DIR", &runtime.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
            next_id: 1,
        }
    }

    fn call(&mut self, name: &str, arguments: &str) -> (bool, Json) {
        let id = self.next_id;
        self.next_id += 1;
        writeln!(
            self.input.as_mut().unwrap(),
            r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{name}","arguments":{arguments}}}}}"#,
        )
        .unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        assert!(
            line.starts_with('{') && line.ends_with('\n'),
            "Invalid stdout frame {line:?}"
        );
        let reply = parse(&line);
        assert_eq!(reply.get("jsonrpc"), Some(&text("2.0")));
        assert_eq!(reply.get("id"), Some(&Json::Num(id.to_string())));
        let result = reply.get("result").expect("expected tool result");
        let content = result.get("content").unwrap().as_array().unwrap();
        assert_eq!(content.len(), 1);
        assert_eq!(content[0].get("type"), Some(&text("text")));
        let payload = parse(content[0].get("text").unwrap().as_str().unwrap());
        (result.get("isError") == Some(&Json::Bool(true)), payload)
    }

    fn payload(&mut self, tool: &str, args: &str) -> Json {
        let (failed, payload) = self.call(tool, args);
        assert!(!failed, "{tool} failed: {payload:?}");
        payload
    }

    fn error(&mut self, tool: &str, args: &str) -> Json {
        let (failed, payload) = self.call(tool, args);
        assert!(failed, "{tool} succeeded: {payload:?}");
        payload
    }

    fn windows(&mut self) -> Vec<Json> {
        self.payload("flea_windows", "{}")
            .get("windows")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|window| {
                assert_eq!(window.get("role"), Some(&text("browser")));
                window.get("pid").unwrap().clone()
            })
            .collect()
    }

    fn finish(mut self) {
        self.input.take();
        let mut trailing = String::new();
        assert_eq!(
            self.output.read_line(&mut trailing).unwrap(),
            0,
            "{trailing:?}"
        );
        let stderr = io::read_to_string(self.child.stderr.take().unwrap()).unwrap();
        assert!(self.child.wait().unwrap().success(), "{stderr}");
        assert!(stderr.is_empty(), "{stderr}");
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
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
