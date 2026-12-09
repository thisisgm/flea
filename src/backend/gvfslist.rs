// A gvfs FUSE directory lists through one gio child; see AGENTS.md "Two-phase listing".
use crate::backend::child::{wait_for_exit, Woke};
use crate::backend::extclass;
use crate::backend::listing::Listing;
use flea::bytename::ExactText as _;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[path = "gvfslist_rows.rs"]
mod rows;
#[cfg(test)]
pub(crate) use rows::build_listing;
#[cfg(test)]
use rows::mode_for;
pub(crate) use rows::{build_listing_before, parse_line};

// Sample input: gio list -u -a standard::type,standard::size,time::modified,standard::symlink-target,unix::mode --nofollow-symlinks -h <path>
const GIO_ATTRS: &str =
    "standard::type,standard::size,time::modified,standard::symlink-target,unix::mode";
// A 10k NAS folder answers in about 1.1 s; 15 s of no output bounds a hung daemon, never a large listing.
pub const GIO_TIMEOUT: Duration = Duration::from_secs(15);
// One prefix check, so local and USB paths take exactly today's code past it.
pub fn is_gvfs(path: &Path) -> bool {
    if extclass::gvfs_class(path).is_some() {
        return true;
    }
    // extclass recognises /run/user/*/gvfs; a session with XDG_RUNTIME_DIR elsewhere keeps the same root.
    match std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|v| !v.is_empty())
    {
        Some(root) => path.exact_text().starts_with(&format!("{}/gvfs/", root)),
        None => false,
    }
}

// The test seam for the gio binary: FLEA_GIO_BIN names a fake in tests, "gio" otherwise.
pub fn gio_bin() -> String {
    std::env::var("FLEA_GIO_BIN")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "gio".to_string())
}

// One gio child per listing; any failure falls back to readdir and says nothing to the user.
pub fn list_via_gio(
    path: &str,
    hidden: bool,
    gio: &str,
    timeout: Duration,
) -> Result<(Listing, f64), String> {
    let start = Instant::now();
    let (bytes, deadline) = raw_output_before(path, gio, timeout)?;
    let text = String::from_utf8(bytes).map_err(|_| "gio output is not UTF-8".to_string())?;
    let listing = build_listing_before(&text, hidden, path, deadline)?;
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
    raw_output_before(path, gio, timeout).map(|(bytes, _)| bytes)
}

fn raw_output_before(
    path: &str,
    gio: &str,
    timeout: Duration,
) -> Result<(Vec<u8>, Instant), String> {
    // Ask for every row so Flea applies its own visibility rules.
    let argv = [
        "list",
        "-u",
        "-a",
        GIO_ATTRS,
        "--nofollow-symlinks",
        "-h",
        path,
    ];
    let mut child = crate::backend::locale::command(gio)
        .args(flea::bytename::args(&argv))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("gio did not start: {}", e))?;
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
    // Each recv rearms the idle deadline, so a large listing never trips it, only a quiet one.
    let mut bytes = Vec::new();
    loop {
        count_recv();
        match rx.recv_timeout(timeout) {
            Ok(chunk) => bytes.extend_from_slice(&chunk),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            // A hung daemon must not strand the listing: kill and reap, then refuse.
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("gio list timed out".to_string());
            }
        }
    }
    // EOF comes with gio's exit; one that closed its output and lingers is killed at the same deadline.
    let deadline = Instant::now() + timeout;
    let woke = wait_for_exit(&child, deadline);
    if !matches!(woke, Woke::Exited) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(if let Woke::Failed(e) = woke {
            format!("gio wait failed: {}", e)
        } else {
            "gio list timed out".to_string()
        });
    }
    // The pidfd says only that gio exited, so the status itself still comes from wait.
    let status = child
        .wait()
        .map_err(|e| format!("gio wait failed: {}", e))?;
    // The sender is dropped, so a join that fails means the reader itself panicked.
    reader.join().map_err(|_| "gio reader failed".to_string())?;
    if !status.success() {
        return Err(format!("gio list exited {}", status));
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
