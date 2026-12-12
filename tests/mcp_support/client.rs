use super::{cli, parse, text, Runtime};
use flea::ipc::agent_wire as rpc;
use flea::jsondoc::Json;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub(crate) const INITIALIZE_PARAMS: &str = r#"{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}}"#;
const RESPONSE_DEADLINE: Duration = Duration::from_secs(12);

pub(crate) struct Client {
    child: Child,
    input: Option<ChildStdin>,
    read_next: Option<mpsc::Sender<()>>,
    output: Option<Receiver<io::Result<String>>>,
    reader: Option<JoinHandle<()>>,
    next_id: u64,
}

impl Client {
    pub(crate) fn start(runtime: &Runtime, flags: &[&str]) -> Self {
        let mut client = Self::uninitialized(runtime, flags);
        let id = client.request("initialize", INITIALIZE_PARAMS);
        let reply = client.reply();
        expect_id(&reply, id);
        assert_eq!(
            reply
                .get("result")
                .and_then(|value| value.get("protocolVersion"))
                .and_then(Json::as_str),
            Some("2025-03-26")
        );
        client.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        client
    }

    pub(crate) fn uninitialized(runtime: &Runtime, flags: &[&str]) -> Self {
        let mut child = cli()
            .args(flags)
            .env("XDG_RUNTIME_DIR", &runtime.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let (send, output) = mpsc::sync_channel(1);
        let (read_next, reads) = mpsc::channel();
        let reader = thread::spawn(move || {
            for () in reads {
                let mut line = String::new();
                let result = stdout.read_line(&mut line).map(|_| line);
                let finished = result.as_ref().map_or(true, String::is_empty);
                if send.send(result).is_err() || finished {
                    break;
                }
            }
        });
        Self {
            child,
            input,
            read_next: Some(read_next),
            output: Some(output),
            reader: Some(reader),
            next_id: 1,
        }
    }

    // Sample input: {"jsonrpc":"2.0","method":"notifications/initialized"}
    pub(crate) fn send(&mut self, frame: &str) {
        writeln!(self.input.as_mut().unwrap(), "{frame}").unwrap();
    }

    pub(crate) fn request(&mut self, method: &str, params: &str) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#,
        ));
        id
    }

    pub(crate) fn send_tool(&mut self, name: &str, arguments: &str) -> u64 {
        self.request(
            "tools/call",
            &format!(r#"{{"name":"{name}","arguments":{arguments}}}"#),
        )
    }

    fn line(&mut self) -> String {
        let _ = self.read_next.as_ref().unwrap().send(());
        match self
            .output
            .as_ref()
            .unwrap()
            .recv_timeout(RESPONSE_DEADLINE)
        {
            Ok(result) => result.expect("read MCP stdout"),
            Err(error) => {
                self.stop();
                panic!("MCP stdout response deadline {RESPONSE_DEADLINE:?}: {error}");
            }
        }
    }

    // Sample input from stdout: {"jsonrpc":"2.0","id":1,"result":{}} followed by a newline.
    pub(crate) fn reply(&mut self) -> Json {
        let line = self.line();
        assert!(line.ends_with('\n'), "Invalid stdout frame {line:?}");
        parse(&line)
    }

    fn call(&mut self, name: &str, arguments: &str) -> (bool, Json) {
        let id = self.send_tool(name, arguments);
        let reply = self.reply();
        expect_id(&reply, id);
        tool_result(&reply)
    }

    pub(crate) fn payload(&mut self, tool: &str, args: &str) -> Json {
        let (failed, payload) = self.call(tool, args);
        assert!(!failed, "{tool} failed: {payload:?}");
        payload
    }

    pub(crate) fn error(&mut self, tool: &str, args: &str) -> Json {
        let (failed, payload) = self.call(tool, args);
        assert!(failed, "{tool} succeeded: {payload:?}");
        payload
    }

    pub(crate) fn windows(&mut self) -> Vec<Json> {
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

    pub(crate) fn close_stdin(&mut self) {
        self.input.take();
    }

    pub(crate) fn finish(mut self) {
        self.close_stdin();
        assert_eq!(self.line(), "");
        let status = self.child.wait().unwrap();
        let stderr = io::read_to_string(self.child.stderr.take().unwrap()).unwrap();
        assert!(status.success(), "{stderr}");
        assert!(stderr.is_empty(), "{stderr}");
    }

    pub(crate) fn close_stdout(&mut self) {
        self.read_next.take();
        self.output.take();
        if let Some(reader) = self.reader.take() {
            reader.join().unwrap();
        }
    }

    pub(crate) fn expect_exit_with_open_stdin(&mut self, timeout: Duration) {
        assert!(self.input.is_some());
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                let stderr = io::read_to_string(self.child.stderr.take().unwrap()).unwrap();
                assert!(status.success(), "{status}: {stderr}");
                assert!(stderr.is_empty(), "{stderr}");
                return;
            }
            assert!(
                Instant::now() < deadline,
                "child stayed alive with stdin open"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn stop(&mut self) {
        self.input.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.close_stdout();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(crate) fn expect_id(reply: &Json, id: u64) {
    assert_eq!(reply.get("jsonrpc"), Some(&text(rpc::VERSION)));
    assert_eq!(reply.get("id"), Some(&Json::Num(id.to_string())));
}

// Sample input: {"result":{"content":[{"type":"text","text":"{\"pid\":42}"}]}}
pub(crate) fn tool_result(reply: &Json) -> (bool, Json) {
    let result = reply.get("result").expect("expected tool result");
    let content = result.get("content").unwrap().as_array().unwrap();
    assert_eq!(content.len(), 1);
    assert_eq!(content[0].get("type"), Some(&text("text")));
    let payload = parse(content[0].get("text").unwrap().as_str().unwrap());
    (result.get("isError") == Some(&Json::Bool(true)), payload)
}
