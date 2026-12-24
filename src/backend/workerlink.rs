// The backend's side of `flea --thumb-worker`: one worker for the pool, started on demand and recycled after an idle exit; see AGENTS.md "Thumbnail worker".
use crate::backend::jail::{AtomicSandboxPid, Jailed};
use crate::backend::sandbox;
use crate::backend::thumbspec::Spec;
use crate::backend::thumbworker::{NOT_STARTED, NO_LANDLOCK, NO_LIBRARY, READY};
use crate::fdpass;
use crate::oflags::{O_NOFOLLOW, O_NONBLOCK};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

// The worker answers READY after one dlopen and one Landlock probe, measured at tens of milliseconds.
const READY_LIMIT: Duration = Duration::from_secs(5);
// open(2) flags: never block on a fifo swapped in after the listing, never follow a link at the temp's name.
const O_NOCTTY: i32 = 0o400;
// poll(2) POLLIN, and EINTR, which is a retry.
const POLLIN: i16 = 1;
const EINTR: i32 = 4;

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
}

enum State {
    Unstarted,
    Running {
        jailed: crate::backend::jail::Jailed,
        requests: Arc<OwnedFd>,
    },
    Gone,
}

pub(crate) struct Cancelled;

pub struct WorkerLink {
    state: Arc<Mutex<State>>,
    image: crate::backend::imgthumb::link::ImageWorkerLink,
    #[cfg(test)]
    spawner: Option<TestSpawner>,
}

#[cfg(test)]
type TestSpawner =
    Box<dyn Fn() -> Result<(crate::backend::jail::Jailed, OwnedFd), String> + Send + Sync>;

// Sample Exec, the one ffmpegthumbnailer ships: "ffmpegthumbnailer -i %i -o %o -s %s -f"; any other program, flag or spelling stays on the exec path.
pub fn worker_shape(spec: &Spec) -> Option<bool> {
    let mut tokens = spec.exec.iter().map(String::as_str);
    let program = tokens.next()?;
    if Path::new(program).file_name()?.to_str()? != "ffmpegthumbnailer" {
        return None;
    }
    let (mut input, mut output, mut size, mut film_strip) = (false, false, false, false);
    while let Some(flag) = tokens.next() {
        let seen = match flag {
            "-i" if tokens.next() == Some("%i") => &mut input,
            "-o" if tokens.next() == Some("%o") => &mut output,
            "-s" if tokens.next() == Some("%s") => &mut size,
            "-f" => &mut film_strip,
            _ => return None,
        };
        if *seen {
            return None;
        }
        *seen = true;
    }
    (input && output && size).then_some(film_strip)
}

// What one wait on a socket heard, kept apart so a message never has to guess an exit from a timeout.
#[derive(Debug)]
pub(crate) enum Heard {
    Byte(u8),
    Silence,
    Closed,
    Broken(std::io::Error),
}

// Shared startup error message for both video and image thumbnail workers.
pub(crate) fn why_not_ready(heard: &Heard, lib_name: &str) -> String {
    match heard {
        Heard::Byte(NO_LIBRARY) => format!("{} did not load", lib_name),
        Heard::Byte(NO_LANDLOCK) => {
            String::from("this kernel has no Landlock that can deny a truncation")
        }
        Heard::Byte(other) => format!("it answered the unknown byte {}", other),
        Heard::Silence => format!("it did not answer within {} s", READY_LIMIT.as_secs()),
        Heard::Closed => String::from("it exited before it answered"),
        Heard::Broken(e) => format!("its socket failed: {}", e),
    }
}

// Why a worker that did not answer READY is not serving.
#[cfg(test)]
fn why_not(heard: &Heard) -> String {
    why_not_ready(
        heard,
        &crate::backend::thumbworker::SONAME.to_string_lossy(),
    )
}

// Why a job's answer retires the worker: an N is a failure of this machine inside the child, and anything else but S or F is the worker gone.
pub(crate) fn gone_because(heard: &Heard) -> &'static str {
    match heard {
        Heard::Byte(NOT_STARTED) => "failed a job on this machine",
        _ => "stopped answering",
    }
}

pub(crate) fn spawn_worker_process(
    flag: &str,
    extra_env: Option<(&str, &str)>,
    lib_name: &str,
    on_exit: impl FnOnce(&Arc<AtomicSandboxPid>) + Send + 'static,
) -> Result<(crate::backend::jail::Jailed, OwnedFd), String> {
    let exe = std::fs::canonicalize("/proc/self/exe")
        .map_err(|e| format!("/proc/self/exe did not resolve: {}", e))?;
    let exe_text = exe
        .to_str()
        .ok_or("the flea executable's path is not UTF-8")?
        .to_string();
    let (mine, theirs) = fdpass::pair().map_err(|e| format!("no socket pair: {}", e))?;
    let inner = vec![exe_text, flag.to_string()];
    let mut argv = sandbox::wrap_worker(&inner, &exe);
    if let Some((key, val)) = extra_env {
        let at = argv.len() - inner.len();
        argv.splice(at..at, ["--setenv", key, val].map(String::from));
    }
    sandbox::add_status(&mut argv, inner.len());
    // corner: bwrap's --die-with-parent follows the thread that spawns it, and a pool thread lives as long as the backend.
    let setup = |cmd: &mut std::process::Command| {
        cmd.stdin(Stdio::from(theirs));
        cmd.stdout(Stdio::null());
        cmd.stderr(Stdio::null());
    };
    let mut jailed = crate::backend::jail::spawn_watched(&argv, setup, on_exit)
        .map_err(|e| format!("bwrap did not start: {}", e))?;
    let heard = read_byte(&mine, READY_LIMIT);
    if matches!(heard, Heard::Byte(READY)) {
        return Ok((jailed, mine));
    }
    crate::backend::jail::kill_tree(&mut jailed);
    Err(why_not_ready(&heard, lib_name))
}

pub(crate) enum JobFiles {
    Ready(std::fs::File, std::fs::File),
    NotRegular,
    OutputUnopened,
}

// corner: an input that no longer opens, or a fifo or device swapped in after the listing, judges nothing, and the exec path would fail or hang on it.
pub(crate) fn open_input(input: &Path) -> Option<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOCTTY)
        .open(input)
        .ok()?;
    file.metadata().is_ok_and(|m| m.is_file()).then_some(file)
}

pub(crate) fn open_job_files(input: &Path, output: &Path) -> JobFiles {
    let Some(in_file) = open_input(input) else {
        return JobFiles::NotRegular;
    };
    let Ok(out_file) = std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(O_NOFOLLOW | O_NOCTTY)
        .open(output)
    else {
        return JobFiles::OutputUnopened;
    };
    JobFiles::Ready(in_file, out_file)
}

// Waits for one byte on a socket until the limit; a packet that is not one byte is a broken socket.
pub(crate) fn read_byte(sock: &OwnedFd, limit: Duration) -> Heard {
    let deadline = std::time::Instant::now() + limit;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let ms = left.as_millis().saturating_add(1).min(i32::MAX as u128) as i32;
        let mut fds = PollFd {
            fd: sock.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        };
        let ready = unsafe { poll(&mut fds, 1, ms) };
        if ready == 0 {
            return Heard::Silence;
        }
        if ready < 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(EINTR) {
                continue;
            }
            return Heard::Broken(error);
        }
        return match fdpass::recv(sock.as_raw_fd()) {
            Ok(Some(message)) if message.payload.len() == 1 => Heard::Byte(message.payload[0]),
            Ok(Some(_)) => Heard::Broken(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "a reply was not one byte",
            )),
            Ok(None) => Heard::Closed,
            Err(e) if e.raw_os_error() == Some(EINTR) => continue,
            Err(e) => Heard::Broken(e),
        };
    }
}

// A closed worker socket can arrive before bwrap propagates the exit status, and a busy machine delays that far past an idle one; giving up early turns the worker off for the session.
pub(crate) const IDLE_EXIT_WAIT: Duration = Duration::from_secs(5);
const IDLE_EXIT_POLL: Duration = Duration::from_millis(5);

pub(crate) fn worker_exited_cleanly(
    jailed: &mut crate::backend::jail::Jailed,
    wait_limit: Duration,
) -> bool {
    let deadline = std::time::Instant::now() + wait_limit;
    loop {
        match jailed.child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(IDLE_EXIT_POLL);
            }
            _ => return false,
        }
    }
}

// The retry waits between a status pipe's EOF and the child turning reapable, doubling from the first to the last.
const REAP_FIRST_WAIT: Duration = Duration::from_millis(1);
const REAP_LAST_WAIT: Duration = Duration::from_millis(100);

pub(crate) enum Exit {
    // The state no longer holds the jail that exited.
    Replaced,
    // The status pipe closed but the child is not reapable yet.
    Pending,
    Clean,
    Failed,
}

// Reaps the exited jail's child if the link still runs that jail; the handle is compared by address, and the hook's own clone keeps that address from being reused.
pub(crate) fn reap_exited(running: Option<&mut Jailed>, exited: &Arc<AtomicSandboxPid>) -> Exit {
    let Some(jailed) = running.filter(|jailed| Arc::ptr_eq(&jailed.sandbox_pid, exited)) else {
        return Exit::Replaced;
    };
    match jailed.child.try_wait() {
        Ok(None) => Exit::Pending,
        Ok(Some(status)) if status.success() => Exit::Clean,
        _ => Exit::Failed,
    }
}

// The jail's exit hook: settles the link's state without waiting for a next job. settle answers false while the child is not reapable, and the lock is free between its calls.
// Past IDLE_EXIT_WAIT the next job's send still reaps the child.
pub(crate) fn settle_on_exit<S: Send + 'static>(
    link: Weak<Mutex<S>>,
    settle: fn(&mut S, &Arc<AtomicSandboxPid>) -> bool,
) -> impl FnOnce(&Arc<AtomicSandboxPid>) + Send + 'static {
    move |exited| {
        let deadline = std::time::Instant::now() + IDLE_EXIT_WAIT;
        let mut wait = REAP_FIRST_WAIT;
        while let Some(state) = link.upgrade() {
            let settled = settle(&mut state.lock().unwrap_or_else(|e| e.into_inner()), exited);
            drop(state);
            if settled || std::time::Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(wait);
            wait = (wait * 2).min(REAP_LAST_WAIT);
        }
    }
}

#[path = "workerlink_video.rs"]
mod video;

#[cfg(test)]
#[path = "workerlink_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "workerlink_reap_tests.rs"]
pub(crate) mod reap_tests;
