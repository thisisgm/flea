// Shared gio runner for MTP pushes and GVFS network copy/move/remove, with optional progress and cancel.
use crate::backend::child::exit_fd;
use std::ffi::OsStr;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[path = "gvfsgio_parse.rs"]
mod parse;

use parse::Output;
pub(super) use parse::clean_gio_error;
#[cfg(test)]
pub(super) use parse::parse_progress;

const ERR_LIMIT: usize = 16 * 1024;
const POLL_MS: i32 = 25;
const DRAIN_CHUNKS: usize = 4;
const REMOVE_TIMEOUT: Duration = Duration::from_secs(2);

#[cfg(test)]
thread_local! {
    static SPAWNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TEST_REMOVE_TIMEOUT: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn test_take_spawns() -> usize {
    SPAWNS.with(|slot| slot.replace(0))
}

#[cfg(test)]
pub(super) fn test_set_remove_timeout(timeout: Option<Duration>) {
    TEST_REMOVE_TIMEOUT.with(|slot| slot.set(timeout));
}

fn remove_timeout() -> Duration {
    #[cfg(test)]
    if let Some(timeout) = TEST_REMOVE_TIMEOUT.with(|slot| slot.get()) {
        return timeout;
    }
    REMOVE_TIMEOUT
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Completed,
    Cancelled,
    Occupied,
    NoGio,
}

pub(super) enum MtpError {
    Start(String),
    Run(String),
}

enum GioErr {
    Pipe(String),
    Start(io::Error),
    Io(String),
    Failed(ExitStatus, String),
}

pub(super) fn run_mtp_copy(
    source: &str,
    uri: &str,
    cancel: &AtomicBool,
) -> Result<Outcome, MtpError> {
    // With stdin closed, --interactive prevents clobbering but an overwrite prompt still exits zero.
    let args = [
        "copy",
        "--no-target-directory",
        "--interactive",
        "--",
        source,
        uri,
    ]
    .map(OsStr::new);
    match run_gio(&args, Output::status(None), cancel) {
        Ok(outcome) => Ok(outcome),
        Err(GioErr::Pipe(msg)) => Err(MtpError::Start(msg)),
        Err(GioErr::Start(e)) => Err(MtpError::Start(format!(
            "could not start gio for MTP copy: {e}"
        ))),
        Err(GioErr::Io(msg)) => Err(MtpError::Run(msg)),
        Err(GioErr::Failed(status, stderr)) => {
            let detail = stderr.trim();
            Err(MtpError::Run(if detail.is_empty() {
                format!("gio copy failed ({status})")
            } else {
                detail.to_string()
            }))
        }
    }
}

pub(super) fn run_copy(
    src: &OsStr,
    dst: &OsStr,
    total: u64,
    on_progress: &mut dyn FnMut(u64),
    cancel: &AtomicBool,
) -> Result<Outcome, String> {
    let o = OsStr::new;
    let args = [
        o("copy"),
        o("--no-target-directory"),
        o("--interactive"),
        o("--progress"),
        o("--"),
        src,
        dst,
    ];
    run_gvfs(&args, Output::status(Some((total, on_progress))), cancel)
}

pub(super) fn run_cat(
    src: &OsStr,
    write: &mut dyn FnMut(&[u8]) -> io::Result<()>,
    cancel: &AtomicBool,
) -> Result<Outcome, String> {
    let o = OsStr::new;
    run_gvfs(&[o("cat"), o("--"), src], Output::Bytes(write), cancel)
}

pub(super) fn run_move(src: &OsStr, dst: &OsStr, cancel: &AtomicBool) -> Result<Outcome, String> {
    let o = OsStr::new;
    let args = [
        o("move"),
        o("--no-target-directory"),
        o("--interactive"),
        o("--no-copy-fallback"),
        o("--"),
        src,
        dst,
    ];
    run_gvfs(&args, Output::status(None), cancel)
}

// Bounded share call for stage checks after an error or cancellation.
pub(super) fn call_bounded<T: Send + 'static>(
    mount_path: &std::path::Path,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let body = crate::backend::iomount::mountinfo().unwrap_or_default();
    crate::backend::iomount::call_with(
        mount_path,
        &body,
        "copy",
        remove_timeout(),
        crate::backend::iomount::STUCK_TTL,
        f,
    )
    .ok()
}

fn run_gvfs(
    args: &[&OsStr],
    output: Output<'_>,
    cancel: &AtomicBool,
) -> Result<Outcome, String> {
    let res = run_gio(args, output, cancel);
    #[cfg(test)]
    if !matches!(res, Err(GioErr::Pipe(_) | GioErr::Start(_))) {
        SPAWNS.with(|slot| slot.set(slot.get() + 1));
    }
    match res {
        Ok(outcome) => Ok(outcome),
        Err(GioErr::Start(e)) if e.kind() == io::ErrorKind::NotFound => Ok(Outcome::NoGio),
        Err(GioErr::Start(e)) => Err(format!("could not start gio: {e}")),
        Err(GioErr::Pipe(msg) | GioErr::Io(msg)) => Err(msg),
        Err(GioErr::Failed(status, stderr)) => {
            let detail = clean_gio_error(&stderr);
            Err(if detail.is_empty() {
                format!("gio failed ({status})")
            } else {
                detail
            })
        }
    }
}

fn run_gio(
    args: &[&OsStr],
    mut output: Output<'_>,
    cancel: &AtomicBool,
) -> Result<Outcome, GioErr> {
    let (stdout, out) =
        make_pipe().map_err(|e| GioErr::Pipe(format!("could not capture gio output: {e}")))?;
    let (stderr, err) =
        make_pipe().map_err(|e| GioErr::Pipe(format!("could not capture gio errors: {e}")))?;
    let mut cmd = Command::new("gio");
    cmd.args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err);
    die_with_parent(&mut cmd);
    let mut child = cmd.spawn().map_err(GioErr::Start)?;

    let result = read_result(&mut child, Some(stdout), Some(stderr), &mut output, cancel);
    let (status, diag) = match result {
        Ok(result) => result,
        Err(e) => {
            stop_child(&mut child);
            if e.kind() == io::ErrorKind::Interrupted && cancel.load(Ordering::Relaxed) {
                return Ok(Outcome::Cancelled);
            }
            return Err(GioErr::Io(format!("could not read gio output: {e}")));
        }
    };
    if !status.success() {
        return Err(GioErr::Failed(
            status,
            String::from_utf8_lossy(&diag).into_owned(),
        ));
    }
    Ok(if output.occupied() {
        Outcome::Occupied
    } else {
        Outcome::Completed
    })
}

// Kill gio immediately if the backend is SIGKILLed so no orphaned upload keeps writing on the share.
pub(in crate::backend) fn die_with_parent(cmd: &mut Command) {
    let parent = std::process::id() as libc::pid_t;
    // SAFETY: pre_exec calls only async-signal-safe prctl and getppid with no allocations or locks.
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(
                libc::PR_SET_PDEATHSIG,
                libc::SIGKILL as libc::c_ulong,
                0,
                0,
                0,
            ) < 0
            {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() != parent {
                return Err(io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
}

fn make_pipe() -> io::Result<(UnixStream, Stdio)> {
    let (reader, writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    Ok((reader, Stdio::from(OwnedFd::from(writer))))
}

fn read_result(
    child: &mut Child,
    mut stdout: Option<UnixStream>,
    mut stderr: Option<UnixStream>,
    output: &mut Output<'_>,
    cancel: &AtomicBool,
) -> io::Result<(ExitStatus, Vec<u8>)> {
    let pidfd = exit_fd(child)?;
    let mut diag = Vec::new();
    let mut status = None;
    loop {
        let out_more = drain_stream(&mut stdout, cancel, |chunk| output.feed(chunk))?;
        let err_more = drain_stream(&mut stderr, cancel, |chunk| {
            let take = chunk.len().min(ERR_LIMIT.saturating_sub(diag.len()));
            diag.extend_from_slice(&chunk[..take]);
            Ok(())
        })?;
        if let Some(status) = status {
            if !out_more && !err_more {
                return Ok((status, diag));
            }
            continue;
        }
        status = child.try_wait()?;
        if status.is_none() && !out_more && !err_more {
            poll_output(&pidfd, stdout.as_ref(), stderr.as_ref())?;
        }
    }
}

fn poll_output(pidfd: &OwnedFd, stdout: Option<&UnixStream>, stderr: Option<&UnixStream>) -> io::Result<()> {
    let mut fds = [pidfd.as_raw_fd(), stdout.map_or(-1, AsRawFd::as_raw_fd), stderr.map_or(-1, AsRawFd::as_raw_fd)]
        .map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
    // SAFETY: The pointer and count cover the writable array, and the borrowed descriptors live through poll.
    if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, POLL_MS) } < 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(())
}

fn drain_stream(
    stream: &mut Option<UnixStream>,
    cancel: &AtomicBool,
    mut on_bytes: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<bool> {
    let mut buf = [0u8; 64 * 1024];
    for _ in 0..DRAIN_CHUNKS {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let Some(reader) = stream.as_mut() else { return Ok(false) };
        match reader.read(&mut buf) {
            Ok(0) => {
                *stream = None;
                return Ok(false);
            }
            Ok(n) => on_bytes(&buf[..n])?,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

fn stop_child(child: &mut Child) {
    let _ = child.kill();
    crate::backend::jailreap::reap_or_hand_off(child);
}
