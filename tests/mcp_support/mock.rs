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
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const MOCK_ROOT: &str = "FLEA_TEST_MCP_ROOT";
const MARKER: &str = ".flea-test-sandbox";
const READY: &str = "MOCK_WINDOW_READY";
const START_TIMEOUT: Duration = Duration::from_secs(5);
const MOCK_READ_TIMEOUT: Duration = Duration::from_secs(5);
const REVISION: u64 = 17;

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
}

impl MockWindow {
    pub(crate) fn start(root: &Path) -> Self {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "mock::window_process", "--nocapture"])
            .env(MOCK_ROOT, root)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let path = root.join("flea-ipc").join(format!("{}.sock", child.id()));
        let mut window = Self { child, path };
        let stdout = window.child.stdout.take().unwrap();
        let (ready, wait) = mpsc::channel();
        thread::spawn(move || {
            let mut lines = BufReader::new(stdout).lines();
            if lines.any(|line| line.as_deref().is_ok_and(|line| line == READY)) {
                let _ = ready.send(());
            }
        });
        wait.recv_timeout(START_TIMEOUT)
            .expect("mock IPC window did not start");
        window
    }

    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }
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
    let endpoint = endpoint::Endpoint::bind(&root).unwrap();
    println!("{READY}");
    io::stdout().flush().unwrap();
    for (connection, stream) in endpoint.listener.incoming().enumerate() {
        let stream = stream.unwrap();
        thread::spawn(move || serve(stream, connection));
    }
}

fn serve(stream: UnixStream, connection: usize) {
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
        let outcome = match request.method.as_str() {
            "agent.capabilities" => Ok(object([
                ("protocol", Json::Str("flea-agent".into())),
                ("role", Json::Str("browser".into())),
                ("pid", number(std::process::id())),
                ("connection", number(connection)),
            ])),
            "agent.snapshot" => {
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
        if wire::write_line(reader.get_mut(), &response.encode()).is_err() || close {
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
