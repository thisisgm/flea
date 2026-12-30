// A gvfs FUSE directory lists through one gio child; see AGENTS.md "Two-phase listing".
use crate::backend::child::{wait_for_exit, Woke};
use crate::backend::extclass;
use crate::backend::listing::Listing;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[path = "gvfslist_rows.rs"]
mod rows;
#[cfg(test)]
pub(crate) use rows::build_listing;
#[cfg(test)]
use rows::mode_for;
pub(crate) use rows::{
    build_listing_before, parse_line, parse_raw_line, read_rules_with_body, RowKind,
};

// Sample input: gio list -u -a standard::type,standard::size,time::modified,standard::symlink-target,unix::mode --nofollow-symlinks -h <path>
const GIO_ATTRS: &str =
    "standard::type,standard::size,time::modified,standard::symlink-target,unix::mode";
// A 10k NAS folder answers in about 1.1 s; 15 s of no output bounds a hung daemon, never a large listing.
pub const GIO_TIMEOUT: Duration = Duration::from_secs(15);
pub fn is_gvfs(path: &Path) -> bool {
    extclass::gvfs_class(path).is_some()
}

#[cfg(test)]
#[test]
fn alternate_bridge_listings_use_gio() {
    let path = Path::new("/home/u/bridge/smb-share:server=nas,share=data");
    assert!(!is_gvfs(path));
    super::gvfsroot::with_test_bridge("/home/u/bridge", || assert!(is_gvfs(path)));
}

#[cfg(test)]
thread_local! {
    static TEST_GIO_BIN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_test_gio_bin(bin: Option<String>) {
    TEST_GIO_BIN.with(|slot| *slot.borrow_mut() = bin);
}

// Structured failure from listing through gio so callers separate spawn/parse fallbacks from timeouts and server refusals.
#[derive(Debug)]
pub(crate) enum GioListError {
    NotStarted(String),
    TimedOut,
    Cancelled,
    Exited { status: String, stderr: String },
    WaitFailed(String),
    Unreadable(String),
}

impl std::fmt::Display for GioListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotStarted(e) => write!(f, "gio did not start: {e}"),
            Self::TimedOut => write!(f, "gio list timed out"),
            Self::Cancelled => write!(f, "gio list cancelled"),
            Self::Exited { status, stderr } if stderr.is_empty() => {
                write!(f, "gio list exited {status}")
            }
            Self::Exited { status, stderr } => write!(f, "gio list exited {status}: {stderr}"),
            Self::WaitFailed(e) => write!(f, "gio wait failed: {e}"),
            Self::Unreadable(e) => write!(f, "{e}"),
        }
    }
}

// The test seam for the gio binary: FLEA_GIO_BIN names a fake in tests, "gio" otherwise.
pub fn gio_bin() -> String {
    #[cfg(test)]
    if let Some(bin) = TEST_GIO_BIN.with(|slot| slot.borrow().clone()) {
        return bin;
    }
    std::env::var("FLEA_GIO_BIN")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "gio".to_string())
}

// One gio child per listing; phones, spawn failures, and unreadable output fall back to readdir, while network share errors and timeouts return to the caller.
pub(crate) fn list_via_gio(
    path: &str,
    hidden: bool,
    gio: &str,
    timeout: Duration,
) -> Result<(Listing, f64), GioListError> {
    let start = Instant::now();
    let (bytes, deadline) = raw_output_before(path, gio, timeout, None)?;
    let text = String::from_utf8(bytes)
        .map_err(|_| GioListError::Unreadable("gio output is not UTF-8".to_string()))?;
    let listing =
        build_listing_before(&text, hidden, path, deadline).map_err(GioListError::Unreadable)?;
    Ok((listing, start.elapsed().as_secs_f64() * 1000.0))
}

// Test builds only: the blocking-wait count, so a test pins the drain to the channel events; a release build has none of it.
#[cfg(test)]
thread_local! {
    static RECV_WAITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn count_recv() {
    RECV_WAITS.with(|v| v.set(v.get() + 1));
}

#[cfg(not(test))]
fn count_recv() {}

// The child half the prefetch subcommand shares: the same argv, the same idle deadline, raw bytes out.
// Sample input: path "/run/user/1000/gvfs/smb-share:server=x,share=y/dir".
pub(crate) fn raw_output(path: &str, gio: &str, timeout: Duration) -> Result<Vec<u8>, String> {
    raw_output_before(path, gio, timeout, None)
        .map(|(bytes, _)| bytes)
        .map_err(|e| e.to_string())
}

// Handed the output so far, answers whether to stop.
pub(crate) type Cancel<'a> = &'a dyn Fn(&[u8]) -> bool;
// How soon a caller that can cancel is asked again while gio is quiet.
const CANCEL_POLL: Duration = Duration::from_millis(50);

pub(crate) fn raw_output_before(
    path: &str,
    gio: &str,
    timeout: Duration,
    cancel: Option<Cancel<'_>>,
) -> Result<(Vec<u8>, Instant), GioListError> {
    raw_output_with(path, gio, GIO_ATTRS, timeout, cancel)
}

#[cfg(test)]
thread_local! {
    static LAST_GIO_PID: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn take_test_gio_pid() -> Option<u32> {
    LAST_GIO_PID.take()
}

pub(crate) fn raw_output_with(
    path: &str,
    gio: &str,
    attrs: &str,
    timeout: Duration,
    cancel: Option<Cancel<'_>>,
) -> Result<(Vec<u8>, Instant), GioListError> {
    let cancelled = |so_far: &[u8]| cancel.is_some_and(|asked| asked(so_far));
    let step = if cancel.is_some() { CANCEL_POLL.min(timeout) } else { timeout };
    if cancelled(&[]) {
        return Err(GioListError::Cancelled);
    }
    // Ask for every row so Flea applies its own visibility rules.
    let argv = [
        "list",
        "-u",
        "-a",
        attrs,
        "--nofollow-symlinks",
        "-h",
        path,
    ];
    let mut command = crate::backend::locale::command(gio);
    command
        .env("LANGUAGE", "en")
        .args(flea::bytename::args(&argv))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // A backend that closes over a silent server leaves no gio behind.
    crate::backend::copyfile::die_with_parent(&mut command);
    let mut child = command
        .spawn()
        .map_err(|e| GioListError::NotStarted(e.to_string()))?;
    #[cfg(test)]
    LAST_GIO_PID.set(Some(child.id()));
    // Drain stderr bounded to 4 KiB so a chatty error never blocks exit and can name the failure.
    let stderr = child.stderr.take();
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut err) = stderr {
            use std::io::Read;
            let mut chunk = [0u8; 1024];
            loop {
                match err.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        let room = 4096usize.saturating_sub(buf.len());
                        if room > 0 {
                            buf.extend_from_slice(&chunk[..n.min(room)]);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        String::from_utf8_lossy(&buf).trim().to_string()
    });
    // The reader sends one message per chunk and closes at EOF, so the wait below is exact.
    let stdout = child.stdout.take();
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let reader = std::thread::spawn(move || {
        if let Some(mut out) = stdout {
            use std::io::Read;
            let mut chunk = [0u8; 8192];
            loop {
                match out.read(&mut chunk) {
                    Ok(0) => break,
                    // A gone receiver means the idle deadline fired; the kill below ends this read.
                    Ok(n) => {
                        if tx.send(chunk[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
    });
    // Each chunk rearms the idle deadline, so a large listing never trips it, only a quiet one.
    let (mut bytes, mut last) = (Vec::new(), Instant::now());
    // A hung daemon must not strand the caller: kill and reap, then refuse.
    let stop = |child: &mut std::process::Child, why| {
        let _ = child.kill();
        let _ = child.wait();
        Err(why)
    };
    loop {
        if cancelled(&bytes) {
            return stop(&mut child, GioListError::Cancelled);
        }
        count_recv();
        match rx.recv_timeout(step.min(timeout.saturating_sub(last.elapsed()))) {
            Ok(chunk) => {
                bytes.extend_from_slice(&chunk);
                last = Instant::now();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) if last.elapsed() < timeout => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return stop(&mut child, GioListError::TimedOut);
            }
        }
    }
    // EOF comes with gio's exit; one that closed its output and lingers is killed at the same deadline.
    let deadline = Instant::now() + timeout;
    loop {
        match wait_for_exit(&child, deadline.min(Instant::now() + step)) {
            Woke::Exited => break,
            Woke::Failed(e) => return stop(&mut child, GioListError::WaitFailed(e.to_string())),
            Woke::Deadline if Instant::now() >= deadline => {
                return stop(&mut child, GioListError::TimedOut);
            }
            Woke::Deadline if cancelled(&bytes) => {
                return stop(&mut child, GioListError::Cancelled);
            }
            Woke::Deadline => {}
        }
    }
    // The pidfd says only that gio exited, so the status itself still comes from wait.
    let status = child
        .wait()
        .map_err(|e| GioListError::WaitFailed(e.to_string()))?;
    // The sender is dropped, so a join that fails means the reader itself panicked.
    reader
        .join()
        .map_err(|_| GioListError::WaitFailed("gio reader failed".to_string()))?;
    let err_text = err_reader.join().unwrap_or_default();
    if !status.success() {
        return Err(GioListError::Exited {
            status: status.to_string(),
            stderr: err_text,
        });
    }
    Ok((bytes, deadline))
}

#[cfg(test)]
#[path = "gvfslist_process_tests.rs"]
mod process_tests;
#[cfg(test)]
#[path = "gvfslist_rows_tests.rs"]
mod rows_tests;

#[cfg(test)]
fn fake_gio(dir: &super::testdir::TestDir, name: &str, body: &str) -> String {
    dir.script(name, body).to_string_lossy().into_owned()
}

#[cfg(test)]
#[path = "gvfslist_dot_hidden_tests.rs"]
mod dot_hidden_tests;
