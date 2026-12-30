// Shared gio runner for MTP pushes and GVFS network copy/move/remove, with optional progress and cancel.
use crate::backend::child::{wait_for_exit, Woke};
use std::ffi::OsStr;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[path = "gvfsgio_parse.rs"]
mod parse;

use parse::Output;
pub(super) use parse::clean_gio_error;
#[cfg(test)]
pub(super) use parse::parse_progress;

const ERR_LIMIT: usize = 16 * 1024;
const POLL_STEP: Duration = Duration::from_millis(25);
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
    let (mut stdout, out) =
        make_pipe().map_err(|e| GioErr::Pipe(format!("could not capture gio output: {e}")))?;
    let (mut stderr, err) =
        make_pipe().map_err(|e| GioErr::Pipe(format!("could not capture gio errors: {e}")))?;
    let mut cmd = Command::new("gio");
    cmd.args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err);
    die_with_parent(&mut cmd);
    let mut child = cmd.spawn().map_err(GioErr::Start)?;

    let mut diag = Vec::new();
    let status = loop {
        if let Err(e) = drain_both(&mut stdout, &mut stderr, &mut output, &mut diag, cancel) {
            stop_child(&mut child);
            if e.kind() == io::ErrorKind::Interrupted && cancel.load(Ordering::Relaxed) {
                return Ok(Outcome::Cancelled);
            }
            return Err(GioErr::Io(format!("could not read gio output: {e}")));
        }
        if cancel.load(Ordering::Relaxed) {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    stop_child(&mut child);
                    return Ok(Outcome::Cancelled);
                }
                Err(e) => {
                    stop_child(&mut child);
                    return Err(GioErr::Io(format!("could not wait for gio: {e}")));
                }
            }
        }
        match wait_for_exit(&child, Instant::now() + POLL_STEP) {
            Woke::Deadline => {}
            Woke::Exited => {
                break child
                    .wait()
                    .map_err(|e| GioErr::Io(format!("could not wait for gio: {e}")))?;
            }
            Woke::Failed(e) => {
                stop_child(&mut child);
                return Err(GioErr::Io(format!("could not wait for gio: {e}")));
            }
        }
    };
    if matches!(&output, Output::Bytes(_)) && cancel.load(Ordering::Relaxed) {
        return Ok(Outcome::Cancelled);
    }
    drain_both(&mut stdout, &mut stderr, &mut output, &mut diag, cancel)
        .map_err(|e| GioErr::Io(format!("could not read gio output: {e}")))?;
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

fn drain_both(
    stdout: &mut UnixStream,
    stderr: &mut UnixStream,
    output: &mut Output<'_>,
    diag: &mut Vec<u8>,
    cancel: &AtomicBool,
) -> io::Result<()> {
    // Only byte streams stop mid-drain. Copy/move still parse a completed helper's final status.
    drain_stream(stdout, |chunk| {
        if matches!(&output, Output::Bytes(_)) && cancel.load(Ordering::Relaxed) {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        output.feed(chunk)
    })?;
    drain_stream(stderr, |chunk| {
        let take = chunk.len().min(ERR_LIMIT.saturating_sub(diag.len()));
        diag.extend_from_slice(&chunk[..take]);
        Ok(())
    })
}

fn drain_stream(stream: &mut UnixStream, mut on_bytes: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
    let mut buf = [0u8; 64 * 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => on_bytes(&buf[..n])?,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(());
            }
            Err(e) => return Err(e),
        }
    }
}

fn stop_child(child: &mut Child) {
    let _ = child.kill();
    crate::backend::jailreap::reap_or_hand_off(child);
}
