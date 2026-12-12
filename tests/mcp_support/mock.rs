use flea::ipc::{agent_wire as rpc, endpoint, wire};
use flea::jsondoc::Json;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::{
    fs::PermissionsExt,
    net::{UnixListener, UnixStream},
};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

const MOCK_ROOT: &str = "FLEA_TEST_MCP_ROOT";
const MOCK_MODE: &str = "FLEA_TEST_MCP_MODE";
const MARKER: &str = ".flea-test-sandbox";
const READY: &str = "MOCK_WINDOW_READY";
const WAIT_STARTED: &str = "MOCK_WAIT_STARTED";
const WAIT_DISCONNECTED: &str = "MOCK_WAIT_DISCONNECTED";
const WAIT_PARTIAL_REPLY: &str = "MOCK_WAIT_PARTIAL_REPLY";
const IDLE_DISCONNECTED: &str = "MOCK_IDLE_DISCONNECTED";
const SNAPSHOT_STARTED: &str = "MOCK_SNAPSHOT_STARTED";
const START_TIMEOUT: Duration = Duration::from_secs(5);
const MOCK_READ_TIMEOUT: Duration = Duration::from_secs(5);
const REVISION: u64 = 17;
const DELAYED_REPLY: Duration = Duration::from_millis(5_250);
const PARTIAL_REPLY_CHUNK_DELAY: Duration = Duration::from_millis(2_500);
pub(super) const LATE_DISCONNECT: Duration = Duration::from_millis(850);
pub(super) const DELAY_SNAPSHOT_ROW_LIMIT: u64 = 7;
const DELAYED_SNAPSHOT: Duration = Duration::from_millis(500);

#[derive(Clone, Copy)]
pub(crate) enum MockMode {
    Browser,
    Picker,
    Overloaded,
}

impl MockMode {
    fn name(self) -> &'static str {
        match self {
            Self::Browser => "browser",
            Self::Picker => "picker",
            Self::Overloaded => "overloaded",
        }
    }

    // Sample input: FLEA_TEST_MCP_MODE=picker.
    fn from_env() -> Self {
        match std::env::var(MOCK_MODE).as_deref() {
            Ok("picker") => Self::Picker,
            Ok("overloaded") => Self::Overloaded,
            Ok("browser") => Self::Browser,
            _ => panic!("missing MCP fixture mode"),
        }
    }
}

pub(crate) struct Runtime(pub(crate) PathBuf);

impl Runtime {
    pub(crate) fn new() -> Self {
        let result = Command::new("mktemp")
            .args(["-d", "/tmp/flea-mcp-test.XXXXXX"])
            .output()
            .unwrap();
        assert!(result.status.success());
        let root = PathBuf::from(String::from_utf8(result.stdout).unwrap().trim());
        assert!(root.is_absolute());
        fs::write(root.join(MARKER), "Flea MCP fixture\n").unwrap();
        Self(root)
    }

    pub(crate) fn inactive_socket(&self) -> InactiveSocket {
        let path = endpoint::directory(&self.0)
            .unwrap()
            .join(format!("{}.sock", std::process::id()));
        let listener = UnixListener::bind(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        InactiveSocket {
            listener: Some(listener),
            path,
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        assert!(self.0.is_absolute() && self.0.join(MARKER).is_file());
        let _ = fs::remove_dir(self.0.join("flea-ipc"));
        let _ = fs::remove_file(self.0.join(MARKER));
        let _ = fs::remove_dir(&self.0);
    }
}

pub(crate) struct InactiveSocket {
    pub(crate) listener: Option<UnixListener>,
    path: PathBuf,
}

impl Drop for InactiveSocket {
    fn drop(&mut self) {
        assert!(self.path.is_absolute());
        let _ = fs::remove_file(&self.path);
    }
}

pub(crate) struct MockWindow {
    child: Child,
    path: PathBuf,
    events: mpsc::Receiver<&'static str>,
}

impl MockWindow {
    pub(crate) fn start(root: &Path) -> Self {
        Self::start_with(root, MockMode::Browser)
    }

    pub(crate) fn start_with(root: &Path, mode: MockMode) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "mock::window_process", "--nocapture"])
            .env(MOCK_ROOT, root)
            .env(MOCK_MODE, mode.name())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let prefix = if matches!(mode, MockMode::Picker) {
            "picker-"
        } else {
            ""
        };
        let path = root
            .join("flea-ipc")
            .join(format!("{prefix}{}.sock", child.id()));
        let stdout = child.stdout.take().unwrap();
        let (send, events) = mpsc::channel();
        let window = Self {
            child,
            path,
            events,
        };
        thread::spawn(move || read_events(stdout, send));
        window.expect_event(READY);
        window
    }

    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    pub(crate) fn expect_wait(&self) {
        self.expect_event(WAIT_STARTED);
    }

    pub(crate) fn expect_wait_disconnect(&self) {
        self.expect_event(WAIT_DISCONNECTED);
    }

    pub(crate) fn expect_partial_reply(&self) {
        self.expect_event(WAIT_PARTIAL_REPLY);
    }

    pub(crate) fn expect_idle_disconnect(&self) {
        self.expect_event(IDLE_DISCONNECTED);
    }

    pub(crate) fn expect_snapshot(&self) {
        self.expect_event(SNAPSHOT_STARTED);
    }

    fn expect_event(&self, expected: &str) {
        assert_eq!(
            self.events.recv_timeout(START_TIMEOUT).expect(expected),
            expected
        );
    }
}

// Sample input: test mock::window_process ... MOCK_WINDOW_READY
fn read_events(stdout: impl io::Read, send: mpsc::Sender<&'static str>) {
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Some(event) = [
            READY,
            WAIT_STARTED,
            WAIT_DISCONNECTED,
            WAIT_PARTIAL_REPLY,
            IDLE_DISCONNECTED,
            SNAPSHOT_STARTED,
        ]
        .into_iter()
        .find(|event| line.split_ascii_whitespace().last() == Some(event))
        {
            if send.send(event).is_err() {
                break;
            }
        }
    }
}

fn emit_event(event: &str) {
    println!("{event}");
    io::stdout().flush().unwrap();
}

impl Drop for MockWindow {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        assert!(self.path.is_absolute());
        let _ = fs::remove_file(&self.path);
    }
}

#[test]
fn window_process() {
    let Some(root) = std::env::var_os(MOCK_ROOT).map(PathBuf::from) else {
        return;
    };
    let mode = MockMode::from_env();
    let endpoint = match mode {
        MockMode::Picker => endpoint::Endpoint::bind_picker(&root),
        _ => endpoint::Endpoint::bind(&root),
    }
    .unwrap();
    let wait_connections = Arc::new(Mutex::new(Vec::new()));
    emit_event(READY);
    for (connection, stream) in endpoint.listener.incoming().enumerate() {
        let stream = stream.unwrap();
        let wait_connections = Arc::clone(&wait_connections);
        thread::spawn(move || serve(stream, connection, mode, &wait_connections));
    }
}

fn serve(
    stream: UnixStream,
    connection: usize,
    mode: MockMode,
    wait_connections: &Mutex<Vec<usize>>,
) {
    endpoint::verify_peer(&stream).unwrap();
    stream.set_read_timeout(Some(MOCK_READ_TIMEOUT)).unwrap();
    stream.set_write_timeout(Some(MOCK_READ_TIMEOUT)).unwrap();
    let mut reader = BufReader::new(stream);
    let mut saw_snapshot = false;
    while let Ok(request) = rpc::read_request(&mut reader) {
        let params = request.params.unwrap_or(Json::Null);
        assert!(params.get("pid").is_none());
        let text = params.get("text").and_then(Json::as_str);
        let close = request.method == "agent.query" && text == Some("close_after_reply");
        if request.method == "agent.wait" {
            wait_connections.lock().unwrap().push(connection);
            match params.get("path_eq").and_then(Json::as_str) {
                Some("delay_reply") => {
                    emit_event(WAIT_STARTED);
                    thread::sleep(DELAYED_REPLY);
                }
                Some("await_disconnect") => {
                    reader.get_ref().set_read_timeout(None).unwrap();
                    emit_event(WAIT_STARTED);
                    assert!(reader.fill_buf().unwrap().is_empty());
                    emit_event(WAIT_DISCONNECTED);
                    return;
                }
                Some("close_during_wait") if connection == 0 => {
                    emit_event(WAIT_STARTED);
                    thread::sleep(LATE_DISCONNECT);
                    drop(reader);
                    emit_event(WAIT_DISCONNECTED);
                    return;
                }
                Some("partial_reply") => {
                    emit_event(WAIT_STARTED);
                    reader
                        .get_mut()
                        .write_all(b"{\"jsonrpc\":\"2.0\",")
                        .unwrap();
                    thread::sleep(PARTIAL_REPLY_CHUNK_DELAY);
                    reader.get_mut().write_all(b"\"id\":1,").unwrap();
                    emit_event(WAIT_PARTIAL_REPLY);
                    continue;
                }
                _ => {}
            }
        }
        let outcome = match request.method.as_str() {
            "agent.capabilities" if matches!(mode, MockMode::Overloaded) => {
                Err(rpc::Error::new(rpc::OVERLOADED, "Window busy"))
            }
            "agent.capabilities" => Ok(object([
                ("protocol", Json::Str("flea-agent".into())),
                ("role", Json::Str(mode.name().into())),
                ("pid", number(std::process::id())),
                ("connection", number(connection)),
                (
                    "wait_connections",
                    Json::Arr(
                        wait_connections
                            .lock()
                            .unwrap()
                            .iter()
                            .map(number)
                            .collect(),
                    ),
                ),
            ])),
            "agent.snapshot" => {
                if params.get("row_limit") == Some(&number(DELAY_SNAPSHOT_ROW_LIMIT)) {
                    emit_event(SNAPSHOT_STARTED);
                    thread::sleep(DELAYED_SNAPSHOT);
                }
                saw_snapshot = true;
                Ok(object([("revision", number(REVISION)), ("params", params)]))
            }
            "agent.diff" if !saw_snapshot => {
                let mut error =
                    rpc::Error::new(rpc::STALE_REVISION, "No snapshot on this connection");
                error.data = Some(object([("revision", number(REVISION))]));
                Err(error)
            }
            "agent.diff" | "agent.query" | "agent.wait" => Ok(object([
                ("method", Json::Str(request.method)),
                ("params", params),
                ("connection", number(connection)),
            ])),
            method => panic!("Unexpected IPC method {method}"),
        };
        let response = rpc::Response {
            id: request.id.unwrap(),
            outcome,
        };
        if wire::write_line(reader.get_mut(), &response.encode()).is_err() {
            break;
        }
        if close {
            drop(reader);
            emit_event(IDLE_DISCONNECTED);
            break;
        }
    }
}

fn object<const N: usize>(fields: [(&str, Json); N]) -> Json {
    Json::Obj(fields.map(|(key, value)| (key.into(), value)).into())
}

fn number(value: impl ToString) -> Json {
    Json::Num(value.to_string())
}
