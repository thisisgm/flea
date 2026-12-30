//! Taildrop send jobs run taildrop_send::command cooperatively with bounded stderr and cancellation.
use crate::backend::child::{wait_for_exit, Woke};
use crate::backend::jobwork::{failures, SendTransport, Spec, Work};
use crate::backend::menu_actions::Selected;
use crate::backend::opsdispatch::Ops;
use crate::backend::opsreq::OpMsg;
use crate::backend::printtool::{asked, unchanged};
use crate::backend::undo::ItemIdentity;
use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc::Sender, Arc};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(25);
const DRAIN: Duration = Duration::from_millis(250);
// A large file on a slow link may run for hours, while a hung peer still terminates cleanly.
const SEND_TIMEOUT: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_STDERR: usize = 4096;
const MAX_READS_PER_TURN: usize = 32;
const SEND_SIZE_STAT_LIMIT: usize = 4096;
const SIGTERM: i32 = 15;
const SIGKILL: i32 = 9;
const ESRCH: i32 = 3;
const PR_SET_PDEATHSIG: i32 = 1;
pub(crate) const CANCELLED: &str = "Send cancelled.";

unsafe extern "C" {
    fn getppid() -> i32;
    fn prctl(option: i32, ...) -> i32;
}

pub(crate) struct Send {
    pub peer: String,
    pub paths: Vec<String>,
    pub request: usize,
    pub items: Option<Vec<Selected>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Ok,
    Cancelled,
    Failed(String),
}

// One look at a file before the program starts: a silent server ends it after its limit, and Cancel at once.
fn look<T: std::marker::Send + 'static>(
    path: &Path,
    cancel: &AtomicBool,
    f: impl FnOnce(&Path) -> T + std::marker::Send + 'static,
) -> Result<T, String> {
    #[cfg(test)]
    let f = silent_tests::turn(f);
    let stop = || cancel.load(Ordering::Relaxed);
    let probe = crate::backend::iomount::probe_write(path, true, Some(&stop));
    unless_cancelled(cancel, probe.map_err(|e| e.msg).and_then(|()| asked(path, cancel, f)))
}

fn unless_cancelled<T>(cancel: &AtomicBool, done: Result<T, String>) -> Result<T, String> {
    if cancel.load(Ordering::Relaxed) { Err(CANCELLED.into()) } else { done }
}

// Reads the sizes for the progress, the identities of a send that came without them, then checks the selection.
// Items stay None until every identity is read, so a retry never takes a part of the files for all of them.
pub(crate) fn check(
    id: usize,
    paths: &[String],
    items: &mut Option<Vec<Selected>>,
    cancel: &AtomicBool,
    tx: &Sender<OpMsg>,
) -> Result<(), String> {
    report_total_bytes(id, paths, cancel, tx)?;
    let sources: Vec<PathBuf> = paths.iter().map(flea::bytename::exact).collect();
    if items.is_none() {
        let mut read = Vec::new();
        for path in &sources {
            if let Ok(meta) = look(path, cancel, Path::symlink_metadata)? {
                read.push(Selected::retry_item(path.clone(), ItemIdentity::record(&meta)));
            }
        }
        *items = Some(read);
    }
    unless_cancelled(cancel, unchanged(items.as_deref(), &sources, cancel))?;
    // The sender opens these names itself, so each folder must still be the one the job was proven on.
    unless_cancelled(cancel, super::super::opsreq::destdir::proved::steady())
}

pub(crate) fn first_folder<'p>(paths: &'p [String], cancel: &AtomicBool) -> Result<Option<&'p String>, String> {
    for path in paths {
        if look(&flea::bytename::view(path), cancel, Path::is_dir)? {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

// Sample output: {"t":"taildropsent","id":4,"ok":true,"cancelled":false,"reason":""}
pub(crate) fn sent_line(request: usize, ok: bool, cancelled: bool, reason: &str) -> String {
    format!(
        r#"{{"t":"taildropsent","id":{request},"ok":{ok},"cancelled":{cancelled},"reason":"{}"}}"#,
        crate::json::escape(reason)
    )
}

// Bounded regular-file size sum run off the main loop for LocalSend, Taildrop and AirDrop jobs.
fn report_total_bytes(
    id: usize,
    paths: &[String],
    cancel: &AtomicBool,
    tx: &Sender<OpMsg>,
) -> Result<u64, String> {
    let mut total = 0u64;
    let mut first = 0u64;
    for (idx, path) in paths.iter().take(SEND_SIZE_STAT_LIMIT).enumerate() {
        if let Ok(meta) = look(&flea::bytename::view(path), cancel, Path::symlink_metadata)?
            && meta.is_file()
        {
            let len = meta.len();
            total = total.saturating_add(len);
            if idx == 0 {
                first = len;
            }
        }
    }
    if total > 0 {
        let file = paths
            .first()
            .map(flea::bytename::exact)
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let _ = tx.send(OpMsg::JobEntries {
            id,
            done: 0,
            total: paths.len(),
            file,
            bytes: 0,
            total_bytes: total,
            item_bytes: if paths.len() == 1 { total } else { first },
        });
    }
    Ok(total)
}

pub(crate) fn request(
    out: &mut impl Write,
    ops: &mut Ops,
    transport: SendTransport,
    name: String,
    id: usize,
    peer: String,
    (paths, menu_id): (Vec<String>, usize),
) {
    let selection = if menu_id == 0 {
        None
    } else {
        let checked = ops.menuactions.as_ref()
            .ok_or_else(|| crate::backend::menu_actions::SELECTION_CHANGED.to_owned())
            .and_then(|menu| menu.take_send_selection(menu_id, transport));
        match checked {
            Ok(items) => Some(items),
            Err(reason) => {
                let line = if transport == SendTransport::AirDrop {
                    super::airdropsend::sent_line(id, "stale", &reason)
                } else {
                    sent_line(id, false, false, &reason)
                };
                let _ = writeln!(out, "{line}");
                return;
            }
        }
    };
    let job = ops.claim_id();
    ops.jobs.submit(
        out,
        job,
        Spec {
            kind: "send",
            label: "Sending",
            target: None,
        },
        Work::Send {
            peer,
            name,
            paths,
            request: id,
            selection,
            transport,
        },
        &ops.detached,
        &ops.tx,
    );
}

pub(crate) fn background(id: usize, send: Send, cancel: Arc<AtomicBool>, tx: Sender<OpMsg>) {
    let mut items = send.items;
    let outcome = match check(id, &send.paths, &mut items, &cancel, &tx) {
        Ok(()) => drive(
            flea::taildrop_send::command,
            &send.peer,
            &send.paths,
            SEND_TIMEOUT,
            &cancel,
        ),
        Err(error) => Outcome::Failed(error),
    };
    let (ok, cancelled, error) = match outcome {
        Outcome::Ok => (true, false, String::new()),
        Outcome::Cancelled => (false, true, CANCELLED.into()),
        Outcome::Failed(msg) => (false, msg == CANCELLED, msg),
    };
    let line = sent_line(send.request, ok, cancelled, &error);
    let _ = tx.send(OpMsg::JobDone {
        id,
        failed: if ok || cancelled {
            Vec::new()
        } else {
            failures(items.as_deref().unwrap_or_default())
        },
        error,
        line,
    });
}

pub(crate) fn drive<F>(
    build: F,
    peer: &str,
    paths: &[String],
    timeout: Duration,
    cancel: &AtomicBool,
) -> Outcome
where
    F: FnOnce(&str, &[String]) -> io::Result<Command>,
{
    if cancel.load(Ordering::Relaxed) {
        return Outcome::Cancelled;
    }
    if paths.is_empty() {
        return Outcome::Failed("Taildrop was given nothing to send.".into());
    }
    if peer.is_empty() {
        return Outcome::Failed("Taildrop was given no target device.".into());
    }
    let folder = match first_folder(paths, cancel) {
        Ok(folder) => folder,
        Err(error) => return Outcome::Failed(error),
    };
    if let Some(folder) = folder {
        let leaf = flea::bytename::view(folder)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| folder.clone());
        return Outcome::Failed(format!("{leaf} is a folder, and Taildrop sends only files."));
    }
    let mut command = match build(peer, paths) {
        Ok(cmd) => cmd,
        Err(err) => return Outcome::Failed(crate::error::io_message(&err)),
    };
    let mut child = match spawn(&mut command) {
        Ok(child) => child,
        Err(err) => {
            return Outcome::Failed(format!(
                "Taildrop could not start: {}.",
                crate::error::io_message(&err)
            ))
        }
    };
    let Some(mut stderr) = child.stderr.take() else {
        stop_child(child, false);
        return Outcome::Failed("Taildrop stderr pipe is missing.".into());
    };
    if let Err(err) = crate::backend::nearbytool::nonblocking(&stderr) {
        stop_child(child, false);
        return Outcome::Failed(format!(
            "Taildrop output could not be read: {}.",
            crate::error::io_message(&err)
        ));
    }
    let deadline = Instant::now() + timeout;
    let mut buf = Vec::new();
    loop {
        drain_stderr(&mut stderr, &mut buf);
        if cancel.load(Ordering::Relaxed) {
            stop_child(child, true);
            return Outcome::Cancelled;
        }
        if Instant::now() >= deadline {
            stop_child(child, true);
            return Outcome::Failed("Taildrop transfer timed out.".into());
        }
        match wait_for_exit(&child, Instant::now() + POLL) {
            Woke::Deadline => {}
            Woke::Failed(err) => {
                stop_child(child, false);
                return Outcome::Failed(crate::error::io_message(&err));
            }
            Woke::Exited => {
                let until = Instant::now() + DRAIN;
                while !drain_stderr(&mut stderr, &mut buf) && Instant::now() < until {
                    std::thread::sleep(POLL);
                }
                let _ = crate::procsignal::signal_group(child.id() as i32, SIGKILL);
                let status = child.wait();
                // Files that had all arrived before the cancel landed were sent.
                return match status {
                    Ok(status) if status.success() => Outcome::Ok,
                    _ if cancel.load(Ordering::Relaxed) => Outcome::Cancelled,
                    Ok(_) => Outcome::Failed(stderr_reason(&buf)),
                    Err(err) => Outcome::Failed(crate::error::io_message(&err)),
                };
            }
        }
    }
}

fn spawn(command: &mut Command) -> io::Result<Child> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .process_group(0);
    let parent = std::process::id() as i32;
    // SAFETY: post-fork closure uses only async-signal-safe prctl and getppid syscalls.
    unsafe {
        command.pre_exec(move || {
            if prctl(PR_SET_PDEATHSIG, SIGKILL as usize, 0usize, 0usize, 0usize) < 0 {
                return Err(io::Error::last_os_error());
            }
            if getppid() != parent {
                return Err(io::Error::from_raw_os_error(ESRCH));
            }
            Ok(())
        });
    }
    command.spawn()
}

fn drain_stderr(pipe: &mut impl Read, out: &mut Vec<u8>) -> bool {
    let mut chunk = [0u8; 2048];
    for _ in 0..MAX_READS_PER_TURN {
        match pipe.read(&mut chunk) {
            Ok(0) => return true,
            Ok(count) => {
                let room = MAX_STDERR.saturating_sub(out.len());
                if room > 0 {
                    out.extend_from_slice(&chunk[..count.min(room)]);
                }
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return true,
        }
    }
    false
}

fn stderr_reason(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    for line in text.lines().rev() {
        let clean: String = line
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        if !clean.is_empty() {
            return clean;
        }
    }
    "Taildrop could not finish the transfer.".into()
}

fn stop_child(mut child: Child, graceful: bool) {
    let pid = child.id() as i32;
    if graceful {
        let _ = crate::procsignal::signal_group(pid, SIGTERM);
        if matches!(wait_for_exit(&child, Instant::now() + DRAIN), Woke::Exited) {
            let _ = crate::procsignal::signal_group(pid, SIGKILL);
            let _ = child.wait();
            return;
        }
    }
    let _ = crate::procsignal::signal_group(pid, SIGKILL);
    if matches!(wait_for_exit(&child, Instant::now() + DRAIN), Woke::Exited) {
        let _ = child.wait();
    } else {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

#[cfg(test)]
#[path = "taildropsend_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "taildropsend_silent_tests.rs"]
mod silent_tests;
