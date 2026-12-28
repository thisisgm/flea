//! Windows native Plugin Protocol v1 child process supervisor (supports .py, .ps1, .cmd, .exe).
use super::{protocol, session::Config, stop::Stop};
use crate::jsondoc::Json;
use crate::ui_logic_plugin_settings::wire::compact;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TIMED_OUT: &str = "plugin timed out";

pub(super) struct Process {
    child: Child,
    input: ChildStdin,
    lines: Receiver<Result<Vec<u8>, String>>,
    peeked: Option<Result<Vec<u8>, String>>,
}

impl Process {
    pub(super) fn start(config: &Config, stop: &Stop) -> Result<Self, String> {
        let _checkout = config
            .startup_lock
            .as_ref()
            .map(|lock| lock())
            .transpose()?;
        let mut child = Self::spawn(config, stop)?;
        let deadline = Instant::now() + config.ready_timeout;
        let input = child.stdin.take().ok_or("missing plugin stdin")?;
        let stdout = child.stdout.take().ok_or("missing plugin stdout")?;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("flea-plugin-stdout".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut buf = Vec::new();
                    match reader.read_until(b'\n', &mut buf) {
                        Ok(0) => {
                            let _ = tx.send(Err("plugin closed stdout".into()));
                            break;
                        }
                        Ok(_) => {
                            if buf.ends_with(b"\n") {
                                buf.pop();
                            }
                            if buf.ends_with(b"\r") {
                                buf.pop();
                            }
                            if tx.send(Ok(buf)).is_err() {
                                break;
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(e.to_string()));
                            break;
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let mut process = Self {
            child,
            input,
            lines: rx,
            peeked: None,
        };
        let hello = |error: String| {
            if error == TIMED_OUT {
                protocol::HELLO_TIMEOUT.to_string()
            } else {
                error
            }
        };
        process
            .write(&config.hello, deadline, stop)
            .map_err(hello)?;
        let (ready, _) = process.read("ready", deadline, stop).map_err(hello)?;
        protocol::ready(&ready)?;
        Ok(process)
    }

    fn spawn(config: &Config, stop: &Stop) -> Result<Child, String> {
        if stop.is_set() {
            return Err("plugin stopped".into());
        }
        let path = config.entry()?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut command = match ext.as_str() {
            "py" => {
                let mut c = Command::new("python.exe");
                c.arg("-u").arg(&path);
                c
            }
            "ps1" => {
                let mut c = Command::new("powershell.exe");
                c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                    .arg(&path);
                c
            }
            "cmd" | "bat" => {
                let mut c = Command::new("cmd.exe");
                c.arg("/C").arg(&path);
                c
            }
            _ => Command::new(&path),
        };
        command
            .current_dir(&config.folder)
            .env("LC_ALL", "C")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        command.spawn().map_err(|e| e.to_string())
    }

    pub(super) fn exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)) | Err(_))
    }

    pub(super) fn id(&self) -> u32 {
        self.child.id()
    }

    pub(super) fn output_fd(&self) -> i32 {
        -1
    }

    pub(super) fn has_buffered(&mut self) -> bool {
        if self.peeked.is_some() {
            return true;
        }
        match self.lines.try_recv() {
            Ok(item) => {
                self.peeked = Some(item);
                true
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.peeked = Some(Err("plugin closed stdout".into()));
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
        }
    }

    pub(super) fn write(
        &mut self,
        value: &Json,
        deadline: Instant,
        stop: &Stop,
    ) -> Result<(), String> {
        if stop.is_set() {
            return Err("plugin stopped".into());
        }
        if Instant::now() >= deadline {
            return Err(TIMED_OUT.into());
        }
        let mut bytes = compact(value).into_bytes();
        if bytes.len() > protocol::MAX_MESSAGE {
            return Err("plugin request exceeds 64 KiB".into());
        }
        bytes.push(b'\n');
        self.input.write_all(&bytes).map_err(|e| e.to_string())?;
        self.input.flush().map_err(|e| e.to_string())
    }

    pub(in crate::plugin_runtime) fn read(
        &mut self,
        expected: &str,
        deadline: Instant,
        stop: &Stop,
    ) -> Result<(Json, usize), String> {
        let limit = if expected == "list" {
            protocol::MAX_LIST_MESSAGE
        } else {
            protocol::MAX_MESSAGE
        };
        loop {
            if stop.is_set() {
                return Err("plugin stopped".into());
            }
            if let Some(item) = self.peeked.take() {
                let line = item?;
                if line.len() > limit {
                    return Err(format!("plugin message exceeds {limit} bytes"));
                }
                let msg = if line.len() > protocol::MAX_MESSAGE {
                    protocol::parse_object(&line)?
                } else {
                    protocol::parse(&line)?
                };
                return Ok((msg, line.len()));
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(TIMED_OUT.into());
            }
            let slice = deadline
                .saturating_duration_since(now)
                .min(Duration::from_millis(50));
            match self.lines.recv_timeout(slice) {
                Ok(Ok(line)) => {
                    if line.len() > limit {
                        return Err(format!("plugin message exceeds {limit} bytes"));
                    }
                    let msg = if line.len() > protocol::MAX_MESSAGE {
                        protocol::parse_object(&line)?
                    } else {
                        protocol::parse(&line)?
                    };
                    return Ok((msg, line.len()));
                }
                Ok(Err(e)) => return Err(e),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("plugin closed stdout".into())
                }
            }
        }
    }
}

/// Blocks at 0% CPU until `pid` exits, using a kernel process handle rather than polling.
pub(super) fn wait_exit(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE,
    };
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return;
    }
    unsafe {
        WaitForSingleObject(handle, INFINITE);
        CloseHandle(handle);
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.input.write_all(b"{\"op\":\"cancel\"}\n");
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
