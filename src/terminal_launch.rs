use crate::{child_output, runtime_program};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_PROBE_OUTPUT: usize = 64 * 1024;
const XDG: &str = "xdg-terminal-exec";
const GHOSTTY_DIRECTORY: &str = "--working-directory=";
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
    pub fn program(&self) -> &OsStr {
        &self.argv[0]
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(self.program());
        command.args(&self.argv[1..]);
        self.in_directory(command)
    }

    pub fn scoped_command(&self, label: &str) -> Command {
        self.scoped_command_in(label, std::env::var_os("PATH").as_deref())
    }

    pub fn scoped_command_in(&self, label: &str, path: Option<&OsStr>) -> Command {
        self.scoped_command_in_batch(label, path, &mut crate::app_scope::Batch::default())
    }

    pub fn scoped_command_in_batch(
        &self,
        label: &str,
        path: Option<&OsStr>,
        batch: &mut crate::app_scope::Batch,
    ) -> Command {
        let command = batch.command_with_args_in_path(self.program(), label, &self.argv[1..], path);
        self.in_directory(command)
    }

    fn in_directory(&self, mut command: Command) -> Command {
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
    let terminal = Terminal::find(path, terminal);
    let printed = terminal.print(directory, Instant::now() + PROBE_TIMEOUT);
    terminal.launch(directory, payload, exec, printed.as_deref())
}

enum Terminal {
    Xdg(PathBuf),
    Standard(PathBuf),
    Missing,
}

impl Terminal {
    fn find(path: Option<&OsStr>, terminal: Option<&OsStr>) -> Self {
        let find = |name| runtime_program::find_in(name, path);
        if let Some(xdg) = find(OsStr::new(XDG)) {
            return Self::Xdg(xdg);
        }
        terminal
            .and_then(find)
            .or_else(|| TERMINALS.iter().find_map(|name| find(OsStr::new(name))))
            .map_or(Self::Missing, Self::Standard)
    }

    fn print(&self, directory: &Path, deadline: Instant) -> Option<Vec<OsString>> {
        let Self::Xdg(program) = self else {
            return None;
        };
        let arg = flag_with_path("--dir=", directory);
        let output = probe_until(program.as_os_str(), &arg, deadline).ok()?;
        printed_argv(&output)
    }

    fn launch<'a>(
        &self,
        directory: &'a Path,
        payload: &[OsString],
        exec: XdgExec,
        printed: Option<&[OsString]>,
    ) -> Launch<'a> {
        if let Some(printed) = printed {
            // Ghostty needs a new instance to honor the working directory.
            let ghostty = is_ghostty(&printed[0]);
            if ghostty || payload.is_empty() {
                let mut argv = printed.to_vec();
                if ghostty {
                    let command = argv
                        .iter()
                        .position(|arg| arg == "-e")
                        .unwrap_or(argv.len());
                    if !payload.is_empty() {
                        argv.truncate(command);
                    }
                    argv.insert(command, GHOSTTY_SINGLE_INSTANCE.into());
                    if !payload.is_empty() {
                        argv.push("-e".into());
                        argv.extend_from_slice(payload);
                    }
                }
                return Launch {
                    argv,
                    directory,
                    inherit_directory: true,
                };
            }
        }
        match self {
            Self::Xdg(program) => xdg_launch(program.clone(), directory, payload, exec),
            Self::Standard(program) => standard_launch(program.clone(), directory, payload),
            Self::Missing => xdg_launch(PathBuf::from(XDG), directory, payload, exec),
        }
    }
}

pub struct CommandBatch {
    terminal: Terminal,
    probes: HashMap<PathBuf, Option<Vec<OsString>>>,
    deadline: Instant,
    ghostty: Option<Vec<OsString>>,
}

impl Default for CommandBatch {
    fn default() -> Self {
        Self {
            terminal: Terminal::find(
                std::env::var_os("PATH").as_deref(),
                std::env::var_os("TERMINAL").as_deref(),
            ),
            probes: HashMap::new(),
            deadline: Instant::now() + PROBE_TIMEOUT,
            ghostty: None,
        }
    }
}

impl CommandBatch {
    pub fn resolve<'a>(&mut self, directory: &'a Path, payload: &[OsString]) -> Launch<'a> {
        let printed = if let Some(cached) = self.probes.get(directory) {
            cached.as_deref()
        } else if matches!(self.terminal, Terminal::Xdg(_)) && Instant::now() < self.deadline {
            self.probes
                .entry(directory.to_owned())
                .or_insert_with(|| self.terminal.print(directory, self.deadline))
                .as_deref()
        } else {
            None
        };
        let relocated;
        let printed = if let Some(argv) = printed {
            self.ghostty = is_ghostty(&argv[0]).then(|| argv.to_vec());
            Some(argv)
        } else if let Some(argv) = &self.ghostty {
            relocated = ghostty_at(argv, directory);
            Some(relocated.as_slice())
        } else {
            None
        };
        self.terminal
            .launch(directory, payload, XdgExec::Separator, printed)
    }
}

fn ghostty_at(argv: &[OsString], directory: &Path) -> Vec<OsString> {
    let mut argv = argv.to_vec();
    let mut has_directory = false;
    for arg in &mut argv[1..] {
        if arg == "-e" {
            break;
        }
        if crate::bytename::os_bytes(arg.as_os_str()).starts_with(GHOSTTY_DIRECTORY.as_bytes()) {
            *arg = flag_with_path(GHOSTTY_DIRECTORY, directory);
            has_directory = true;
        }
    }
    if !has_directory {
        argv.insert(1, flag_with_path(GHOSTTY_DIRECTORY, directory));
    }
    argv
}

fn is_ghostty(program: &OsStr) -> bool {
    Path::new(program).file_name() == Some(OsStr::new("ghostty"))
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
        "ghostty" => Some(GHOSTTY_DIRECTORY),
        "foot" | "kgx" | "gnome-terminal" | "xfce4-terminal" => Some("--working-directory="),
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

fn probe_until(program: &OsStr, directory_arg: &OsStr, deadline: Instant) -> io::Result<Vec<u8>> {
    if Instant::now() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    let mut cmd = Command::new(program);
    cmd.arg("--print-cmd=\\0")
        .arg(directory_arg)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    cmd.process_group(0);
    let child = cmd.spawn()?;
    let (bytes, status) = child_output::capture(child, deadline, MAX_PROBE_OUTPUT, &mut [0; 4096])?;
    if status.success() {
        Ok(bytes)
    } else {
        Err(io::Error::other("terminal probe exited unsuccessfully"))
    }
}

// Sample input: b"ghostty\0--gtk-single-instance=true\0--working-directory=/work/src".
fn printed_argv(bytes: &[u8]) -> Option<Vec<OsString>> {
    let mut words = bytes.split(|byte| *byte == 0);
    let first = words.next().filter(|word| !word.is_empty())?;
    Some(
        std::iter::once(first)
            .chain(words)
            .map(crate::bytename::os_from_bytes)
            .collect(),
    )
}

#[cfg(test)]
#[path = "terminal_launch_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "terminal_launch_probe_tests.rs"]
mod probe_tests;
