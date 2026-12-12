use crate::forkjail::{PollFd, POLLIN, SIGKILL};
use crate::runtime_program;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

extern "C" {
    fn poll(fds: *mut PollFd, count: usize, timeout: i32) -> i32;
}

const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_PROBE_OUTPUT: usize = 64 * 1024;
const XDG: &str = "xdg-terminal-exec";
const GHOSTTY_SINGLE_INSTANCE: &str = "--gtk-single-instance=false";
const TERMINALS: &[&str] = &[
    "ghostty",
    "kitty",
    "alacritty",
    "foot",
    "wezterm",
    "konsole",
    "kgx",
    "ptyxis",
    "gnome-terminal",
    "xfce4-terminal",
    "x-terminal-emulator",
    "xterm",
];

#[derive(Clone, Copy)]
pub enum XdgExec {
    Separator,
    DashE,
}

pub struct Launch<'a> {
    argv: Vec<OsString>,
    directory: &'a Path,
    inherit_directory: bool,
}

impl Launch<'_> {
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.argv[0]);
        command.args(&self.argv[1..]);
        if self.inherit_directory {
            command.current_dir(self.directory);
        }
        command
    }

    // A caller that only carries argv needs to set the working directory before invoking a terminal with no directory option.
    pub fn into_argv(self) -> Vec<OsString> {
        // The GUI needs a UTF-8 program name, so the shell takes any other program path as an argument.
        if !self.inherit_directory && self.argv[0].to_str().is_some() {
            return self.argv;
        }
        let mut argv = vec![
            "/bin/sh".into(),
            "-c".into(),
            "cd -- \"$1\" && shift && exec \"$@\"".into(),
            "flea-terminal".into(),
            self.directory.as_os_str().to_owned(),
        ];
        argv.extend(self.argv);
        argv
    }
}

pub fn resolve<'a>(directory: &'a Path, payload: &[OsString], exec: XdgExec) -> Launch<'a> {
    resolve_in(
        directory,
        payload,
        exec,
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("TERMINAL").as_deref(),
    )
}

pub fn resolve_in<'a>(
    directory: &'a Path,
    payload: &[OsString],
    exec: XdgExec,
    path: Option<&OsStr>,
    terminal: Option<&OsStr>,
) -> Launch<'a> {
    let find = |name| runtime_program::find_in(name, path);
    if let Some(xdg) = find(OsStr::new(XDG)) {
        return with_ghostty_fix(xdg_launch(xdg, directory, payload, exec), payload);
    }
    let fallback = terminal
        .and_then(find)
        .or_else(|| TERMINALS.iter().find_map(|name| find(OsStr::new(name))));
    match fallback {
        Some(program) => standard_launch(program, directory, payload),
        None => xdg_launch(PathBuf::from(XDG), directory, payload, exec),
    }
}

fn flag_with_path(flag: &str, directory: &Path) -> OsString {
    let mut value = OsString::from(flag);
    value.push(directory);
    value
}

fn xdg_launch<'a>(
    program: PathBuf,
    directory: &'a Path,
    payload: &[OsString],
    exec: XdgExec,
) -> Launch<'a> {
    let mut argv = vec![
        program.into_os_string(),
        flag_with_path("--dir=", directory),
    ];
    if !payload.is_empty() {
        argv.push(
            match exec {
                XdgExec::Separator => "--",
                XdgExec::DashE => "-e",
            }
            .into(),
        );
        argv.extend_from_slice(payload);
    }
    Launch {
        argv,
        directory,
        inherit_directory: false,
    }
}

fn working_directory_flag(name: &str) -> Option<&'static str> {
    match name {
        "ghostty" | "foot" | "kgx" | "gnome-terminal" | "xfce4-terminal" => {
            Some("--working-directory=")
        }
        "alacritty" | "ptyxis" => Some("--working-directory"),
        "kitty" => Some("--directory"),
        "wezterm" => Some("--cwd"),
        "konsole" => Some("--workdir"),
        _ => None,
    }
}

fn standard_launch<'a>(program: PathBuf, directory: &'a Path, payload: &[OsString]) -> Launch<'a> {
    let name = program
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or_default();
    let prefix: &[&str] = match (name, payload.is_empty()) {
        ("ghostty", _) => &[GHOSTTY_SINGLE_INSTANCE],
        ("wezterm", true) => &["start"],
        ("wezterm", false) => &["start", "--always-new-process"],
        ("konsole", false) => &["--nofork"],
        ("ptyxis", true) => &["--new-window"],
        ("ptyxis", false) => &["--standalone"],
        ("gnome-terminal", false) => &["--wait"],
        ("xfce4-terminal", false) => &["--disable-server"],
        _ => &[],
    };
    // Console has no working --wait. A unique application ID keeps the new window in this invocation.
    let console_id = (name == "kgx" && !payload.is_empty()).then(console_instance);

    let dir_flag = working_directory_flag(name);
    let execute = match name {
        "kitty" | "foot" | "wezterm" | "kgx" | "ptyxis" | "gnome-terminal" => "--",
        "xfce4-terminal" => "-x",
        _ => "-e",
    };
    let mut argv = vec![program.into_os_string()];
    argv.extend(prefix.iter().map(OsString::from));
    argv.extend(console_id);
    if let Some(flag) = dir_flag {
        if flag.ends_with('=') {
            argv.push(flag_with_path(flag, directory));
        } else {
            argv.extend([OsString::from(flag), directory.as_os_str().to_owned()]);
        }
    }
    if !payload.is_empty() {
        argv.push(execute.into());
        argv.extend_from_slice(payload);
    }
    Launch {
        argv,
        directory,
        inherit_directory: dir_flag.is_none(),
    }
}

fn console_instance() -> OsString {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let instance = NEXT.fetch_add(1, Ordering::Relaxed);
    format!(
        "--gapplication-app-id=com.thisisgm.flea.Console.p{}i{instance}",
        std::process::id()
    )
    .into()
}

// A running Ghostty instance ignores the new working directory, so give its desktop entry a separate instance.
fn with_ghostty_fix<'a>(mut launch: Launch<'a>, payload: &[OsString]) -> Launch<'a> {
    let Some(mut argv) = probe(&launch.argv[0], &launch.argv[1])
        .ok()
        .and_then(|output| printed_argv(&output))
    else {
        return launch;
    };
    if Path::new(&argv[0]).file_name() == Some(OsStr::new("ghostty")) {
        argv.push(GHOSTTY_SINGLE_INSTANCE.into());
        if !payload.is_empty() {
            argv.push("-e".into());
            argv.extend_from_slice(payload);
        }
    } else if !payload.is_empty() {
        return launch;
    }
    launch.argv = argv;
    launch.inherit_directory = true;
    launch
}

fn probe(program: &OsStr, directory_arg: &OsStr) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let mut child = Command::new(program)
        .arg("--print-cmd=\\0")
        .arg(directory_arg)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    let mut stdout = child.stdout.take().expect("probe stdout was piped");
    let output = read_probe(&mut stdout, deadline).and_then(|bytes| {
        let status = await_probe_exit(&mut child, deadline)?;
        Ok((bytes, status))
    });
    let (bytes, status) = match output {
        Ok(result) => result,
        Err(error) => {
            // Kill the group before reaping can release its ID. A helper may have forked a pipe writer.
            let _ = crate::procsignal::signal_group(child.id() as i32, SIGKILL);
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    };
    if status.success() {
        Ok(bytes)
    } else {
        Err(io::Error::other("terminal probe exited unsuccessfully"))
    }
}

fn await_probe_exit(child: &mut Child, deadline: Instant) -> io::Result<ExitStatus> {
    const REAP_STEP: Duration = Duration::from_millis(1);
    // Stdout can close early. Keep the same deadline while waiting for the process itself.
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        std::thread::sleep(left.min(REAP_STEP));
    }
}

fn read_probe(stdout: &mut ChildStdout, deadline: Instant) -> io::Result<Vec<u8>> {
    const POLLHUP: i16 = 0x10;
    let mut output = Vec::new();
    let mut buffer = [0; 4096];
    let mut fd = PollFd {
        fd: stdout.as_raw_fd(),
        events: POLLIN,
        revents: 0,
    };
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let timeout_ms = left.as_nanos().div_ceil(1_000_000) as i32;
        // The pipe has one reader, so a readable or closed pipe can be read without blocking.
        let ready = unsafe { poll(&mut fd, 1, timeout_ms) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if ready == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if fd.revents & (POLLIN | POLLHUP) == 0 {
            return Err(io::Error::other("terminal probe pipe became unreadable"));
        }
        let read_limit = buffer.len().min(MAX_PROBE_OUTPUT + 1 - output.len());
        match stdout.read(&mut buffer[..read_limit]) {
            Ok(0) => return Ok(output),
            Ok(count) if output.len() + count <= MAX_PROBE_OUTPUT => {
                output.extend_from_slice(&buffer[..count]);
            }
            Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

// Sample input: b"ghostty\0--gtk-single-instance=true\0--working-directory=/work/src".
fn printed_argv(bytes: &[u8]) -> Option<Vec<OsString>> {
    let mut words = bytes.split(|byte| *byte == 0);
    let first = words.next().filter(|word| !word.is_empty())?;
    Some(
        std::iter::once(first)
            .chain(words)
            .map(|word| OsStr::from_bytes(word).to_owned())
            .collect(),
    )
}

#[cfg(test)]
#[path = "terminal_launch_tests.rs"]
mod tests;
