//! One child process per job, run off the UI thread; its start and its outcome come back over a channel.
use super::secret::Secret;
#[cfg(unix)]
#[path = "process_input.rs"]
mod input;
#[cfg(unix)]
#[path = "process_io.rs"]
mod output;
#[path = "process_slot.rs"]
mod slot;
use async_channel::{Receiver, Sender};
#[cfg(unix)]
use input::Input;
#[cfg(unix)]
use output::Pipe;
pub(crate) use slot::Cancel;
#[cfg(test)]
pub use slot::KillProbe;
pub use slot::Slot;
use std::ffi::OsString;
use std::io;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// The most output kept from one stream; the rest is drained and dropped.
pub const OUTPUT_CAP: usize = 1 << 20;

/// The code of a job whose program is not installed, apart from -1 so a caller can stop asking.
pub const MISSING: i32 = -2;

/// Escaped descendants cannot hold the runner after the direct child exits.
const DRAIN_AFTER_EXIT: Duration = Duration::from_millis(100);

#[cfg(test)]
#[path = "process_withhold_tests.rs"]
mod withhold_tests;

/// A command line, its added environment, and bytes for its stdin that are never on argv.
#[derive(Debug, Default)]
pub struct Job {
    pub argv: Vec<String>,
    /// Native arguments appended to argv before spawn.
    pub native_args: Vec<OsString>,
    pub env: Vec<(String, String)>,
    pub stdin: Option<Secret>,
}

impl Job {
    /// A C-locale job, so every parsed answer is the untranslated one.
    pub fn c_locale(argv: Vec<String>) -> Self {
        Self {
            argv,
            env: vec![("LC_ALL".into(), "C".into())],
            ..Self::default()
        }
    }

    pub fn plain(argv: &[&str]) -> Self {
        Self {
            argv: argv.iter().map(|s| s.to_string()).collect(),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub fn command_line(&self) -> impl Iterator<Item = &std::ffi::OsStr> {
        self.argv
            .iter()
            .map(std::ffi::OsStr::new)
            .chain(self.native_args.iter().map(OsString::as_os_str))
    }
}

/// How a child ended: its exit code, -1 for a signal or a spawn that failed, MISSING, and what it printed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Outcome {
    pub fn code(code: i32) -> Self {
        Self {
            code,
            ..Self::default()
        }
    }
}

#[derive(Debug)]
pub enum Event {
    Started,
    Exited(Outcome),
}

#[derive(Default)]
pub(super) struct Control {
    pub(super) kill: AtomicBool,
    withhold: AtomicBool,
    #[cfg(unix)]
    bell: output::Bell,
    /// The unreaped child's pid; its group is signalled only under this lock, so the id cannot be reused.
    child: Mutex<Option<u32>>,
}

impl Control {
    fn child(&self) -> std::sync::MutexGuard<'_, Option<u32>> {
        self.child.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Signals the group on the caller's thread without blocking on a stalled spawn, keeping the lock across kill_group so the pid cannot be reaped and reused.
    fn kill(&self) {
        self.kill.store(true, Ordering::SeqCst);
        let guard = match self.child.try_lock() {
            Ok(guard) => Some(guard),
            Err(std::sync::TryLockError::Poisoned(error)) => Some(error.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        };
        if let Some(pid) = guard.as_deref().copied().flatten() {
            kill_group(pid);
        }
        drop(guard);
        #[cfg(unix)]
        self.bell.ring();
    }
}

/// The running job's controls and its event stream.
pub struct Handle {
    pub events: Receiver<Event>,
    control: Arc<Control>,
}

impl Handle {
    /// A handle with no process behind it, for a runner that only records jobs.
    pub fn detached() -> (Self, Sender<Event>) {
        let (send, events) = async_channel::unbounded();
        (
            Self {
                events,
                control: Arc::default(),
            },
            send,
        )
    }

    pub fn kill(&self) {
        self.control.kill();
    }

    pub(crate) fn cancel(&self) -> Cancel {
        Cancel(self.control.clone())
    }

    /// A handle with no process behind it and a probe that reads whether its kill was asked for.
    #[cfg(test)]
    pub fn probed() -> (Self, Sender<Event>, KillProbe) {
        let (send, events) = async_channel::unbounded();
        let control = Arc::<Control>::default();
        (
            Self {
                events,
                control: control.clone(),
            },
            send,
            KillProbe(control),
        )
    }

    /// Closes stdin with nothing written, if the child has not been handed its input yet.
    pub fn withhold_input(&self) {
        self.control.withhold.store(true, Ordering::SeqCst);
        #[cfg(unix)]
        self.control.bell.ring();
    }

    pub fn killed(&self) -> bool {
        self.control.kill.load(Ordering::SeqCst)
    }

    pub fn withheld(&self) -> bool {
        self.control.withhold.load(Ordering::SeqCst)
    }
}

/// Starts jobs; the GUI uses threads, tests record jobs and answer them by hand.
pub trait Runner {
    fn start(&self, job: Job) -> Handle;
}

/// One worker thread per child, asleep until output, the child's exit or a kill.
#[derive(Clone, Copy, Debug, Default)]
pub struct ThreadRunner;

impl Runner for ThreadRunner {
    fn start(&self, job: Job) -> Handle {
        let (send, events) = async_channel::unbounded();
        let control = Arc::new(Control::default());
        let worker = control.clone();
        let spawned = thread::Builder::new()
            .name("flea-device-job".into())
            .spawn(move || super::gio_dbus::run_fast_or(job, &worker, &send, run));
        if spawned.is_err() {
            let (handle, send) = Handle::detached();
            let _ = send.try_send(Event::Exited(Outcome {
                code: -1,
                ..Outcome::default()
            }));
            return handle;
        }
        Handle { events, control }
    }
}

#[cfg(not(unix))]
fn run(job: Job, control: &Control, send: &Sender<Event>) {
    let Some((program, args)) = job.argv.split_first() else {
        let _ = send.send_blocking(Event::Exited(Outcome::code(-1)));
        return;
    };
    if control.kill.load(Ordering::SeqCst) {
        let _ = send.send_blocking(Event::Exited(Outcome::code(-1)));
        return;
    }
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .args(args)
        .args(&job.native_args)
        .envs(job.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match command.output() {
        Ok(out) => {
            let _ = send.send_blocking(Event::Started);
            let _ = send.send_blocking(Event::Exited(Outcome {
                code: out.status.code().unwrap_or(-1),
                stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            }));
        }
        Err(error) => {
            let missing = error.kind() == io::ErrorKind::NotFound;
            let _ = send.send_blocking(Event::Exited(Outcome {
                code: if missing { MISSING } else { -1 },
                stdout: String::new(),
                stderr: error.to_string(),
            }));
        }
    }
}

#[cfg(unix)]
fn run(mut job: Job, control: &Control, send: &Sender<Event>) {
    let Some((program, args)) = job.argv.split_first() else {
        let _ = send.send_blocking(Event::Exited(Outcome::code(-1)));
        return;
    };
    let mut command = Command::new(program);
    command
        .args(args)
        .args(&job.native_args)
        .envs(job.env.iter().map(|(k, v)| (k, v)))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Its own group, so a cancel also ends descendants that have not escaped it.
    command.process_group(0);
    command.stdin(if job.stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    // Killed before it ran, as by an app that is quitting.
    if control.kill.load(Ordering::SeqCst) {
        let _ = send.send_blocking(Event::Exited(Outcome::code(-1)));
        return;
    }
    let spawned = command.spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            let missing = error.kind() == io::ErrorKind::NotFound;
            let _ = send.send_blocking(Event::Exited(Outcome {
                code: if missing { MISSING } else { -1 },
                stdout: String::new(),
                stderr: error.to_string(),
            }));
            return;
        }
    };
    {
        let mut held = control.child();
        *held = Some(child.id());
        // If kill() raced during spawn() or while taking the lock, end the new group immediately.
        if control.kill.load(Ordering::SeqCst) {
            kill_group(child.id());
        }
    }
    let _ = send.send_blocking(Event::Started);
    let mut input = Input::new(child.stdin.take(), job.stdin.take());
    let mut pipes = match output::pipes(&mut child) {
        Ok(pipes) => pipes,
        Err(error) => {
            drop(input);
            kill_group(child.id());
            let _ = child.kill();
            *control.child() = None;
            let _ = child.wait();
            let _ = send.send_blocking(Event::Exited(Outcome {
                code: -1,
                stderr: format!("nonblocking output pipe setup failed: {error}"),
                ..Outcome::default()
            }));
            return;
        }
    };
    let exit = output::pidfd(child.id());
    let mut exited_at: Option<Instant> = None;
    let mut cancelled = false;
    loop {
        if input
            .as_ref()
            .is_some_and(|i| i.withheld(control.withhold.load(Ordering::SeqCst)))
        {
            input = None;
        }
        if control.kill.load(Ordering::SeqCst) && !cancelled {
            input = None;
            kill_group(child.id());
            let _ = child.kill();
            cancelled = true;
        }
        if exited_at.is_none() {
            match leader_exited(child.id()) {
                Ok(false) => {}
                result => {
                    // A natural exit leaves the group alone, since setsid(1) forks before its child escapes it.
                    input = None;
                    if cancelled || result.is_err() {
                        kill_group(child.id());
                    }
                    if result.is_err() {
                        let _ = child.kill();
                    }
                    exited_at = Some(Instant::now());
                }
            }
        }
        if let Some(at) = exited_at {
            if !pipes.iter().any(Pipe::open) {
                break;
            }
            if at.elapsed() >= DRAIN_AFTER_EXIT {
                output::drain_buffered(&mut pipes);
                break;
            }
        }
        // Past the exit only the drain window is left, and the spent pidfd would wake every poll.
        let left = exited_at.map(|at| DRAIN_AFTER_EXIT.saturating_sub(at.elapsed()));
        let watch = exit.as_ref().filter(|_| exited_at.is_none());
        output::read_ready(&mut pipes, &mut input, watch, &control.bell, left);
    }
    let [stdout, stderr] = pipes.map(Pipe::into_text);
    *control.child() = None;
    let status = child.wait().ok();
    let outcome = Outcome {
        code: status.and_then(|s| s.code()).unwrap_or(-1),
        stdout,
        stderr,
    };
    let _ = send.send_blocking(Event::Exited(outcome));
}

#[cfg(unix)]
unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
    fn waitid(kind: i32, id: u32, info: *mut std::ffi::c_void, options: i32) -> i32;
}

#[cfg(unix)]
const SIGKILL: i32 = 9;

/// Observe a Linux child without reaping it, keeping its process group id reserved.
#[cfg(unix)]
fn leader_exited(pid: u32) -> io::Result<bool> {
    const P_PID: i32 = 1;
    const WNOHANG: i32 = 1;
    const WEXITED: i32 = 4;
    const WNOWAIT: i32 = 0x01000000;
    // Linux siginfo_t is 128 bytes; u64 supplies its required alignment.
    let mut info = [0u64; 16];
    // SAFETY: pid is our unreaped child; info holds the entire siginfo_t the call writes.
    let rc = unsafe {
        waitid(
            P_PID,
            pid,
            info.as_mut_ptr().cast(),
            WEXITED | WNOHANG | WNOWAIT,
        )
    };
    if rc == 0 {
        // Linux clears si_signo when no exit is available, as in clip::own::owner_live.
        Ok(info[0] != 0)
    } else {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            Ok(false)
        } else {
            Err(error)
        }
    }
}

/// SIGKILL to the child's group; a pid that is not a real leader above 1 is never signalled.
fn kill_group(pid: u32) {
    #[cfg(unix)]
    {
        let Ok(leader) = i32::try_from(pid) else {
            return;
        };
        if leader > 1 {
            // SAFETY: kill(2) takes plain integers, and a negative leader above 1 names only that group.
            unsafe { kill(-leader, SIGKILL) };
        }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}
