//! One child process per job, run off the UI thread; its start and its outcome come back over a channel.
use super::secret::Secret;
#[path = "process_input.rs"]
mod input;
#[path = "process_io.rs"]
mod output;
#[path = "process_slot.rs"]
mod slot;
#[path = "process_sys.rs"]
mod sys;
use async_channel::{Receiver, Sender};
use input::Input;
use output::Pipe;
pub(crate) use slot::Cancel;
pub use slot::Slot;
#[cfg(test)]
pub use slot::{HeldSpawn, KillProbe};
use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
#[cfg(test)]
use sys::{kill, set_signal_hook};
use sys::{kill_group, leader_exited};

/// The most output kept from one stream; the rest is drained and dropped.
pub const OUTPUT_CAP: usize = 1 << 20;

/// The code of a job whose program is not installed, apart from -1 so a caller can stop asking.
pub const MISSING: i32 = -2;

/// Escaped descendants cannot hold the runner after the direct child exits.
const DRAIN_AFTER_EXIT: Duration = Duration::from_millis(100);
/// Bounded retry window when shutdown kill races an in-flight spawn or contended child lock.
pub(crate) const KILL_RETRY_BOUND: Duration = Duration::from_millis(50);
pub(crate) const KILL_RETRY_SLICE: Duration = Duration::from_millis(2);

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
    pub(super) bell: output::Bell,
    /// True while command.spawn() and initial pid publication are in flight on the worker thread.
    pub(super) spawning: Mutex<bool>,
    pub(super) spawn_done: Condvar,
    /// The unreaped child's pid; its group is signalled only under this lock, so the id cannot be reused.
    pub(super) child: Mutex<Option<u32>>,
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

    /// Shutdown-only kill that retries briefly across mid-spawn lock contention before process exit.
    pub fn kill_for_shutdown(&self) {
        self.control.kill_for_shutdown();
    }

    /// Nonblocking shutdown kill attempt: returns true once signalled or no spawn is in flight.
    pub fn try_kill_nonblocking(&self) -> bool {
        self.control.try_kill_nonblocking()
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

    /// A handle whose in-flight spawn guard remains held until the returned guard is dropped.
    #[cfg(test)]
    pub fn with_held_spawn() -> (Self, Sender<Event>, HeldSpawn, KillProbe) {
        let (send, events) = async_channel::unbounded();
        let control = Arc::<Control>::default();
        *control
            .spawning
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        (
            Self {
                events,
                control: control.clone(),
            },
            send,
            HeldSpawn(control.clone()),
            KillProbe(control),
        )
    }

    /// Closes stdin with nothing written, if the child has not been handed its input yet.
    pub fn withhold_input(&self) {
        self.control.withhold.store(true, Ordering::SeqCst);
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
    // Mark spawn in flight before checking kill so a concurrent quit retries until the pid is visible or reaped.
    let spawn_guard = control.begin_spawn();
    if control.kill.load(Ordering::SeqCst) {
        drop(spawn_guard);
        let _ = send.send_blocking(Event::Exited(Outcome::code(-1)));
        return;
    }
    let spawned = command.spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            drop(spawn_guard);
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
        // If kill() raced during spawn() or while taking the lock, end and reap the child immediately.
        if control.kill.load(Ordering::SeqCst) {
            kill_group(child.id());
            let _ = child.kill();
            *held = None;
            drop(held);
            let _ = child.wait();
            drop(spawn_guard);
            let _ = send.send_blocking(Event::Exited(Outcome::code(-1)));
            return;
        }
    }
    drop(spawn_guard);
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
