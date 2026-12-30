//! AirDrop send jobs stream bounded NDJSON from the bundled CLI.
#[path = "airdropsession.rs"]
mod session;
pub(crate) use session::shutdown;
use crate::backend::jobwork::taildropsend::check;
use crate::backend::menu_actions::Selected;
use crate::backend::opsreq::OpMsg;
use flea::ui_logic_send_share::airdrop;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

pub(crate) struct Send {
    // The discovered device handle.
    pub peer: String,
    pub paths: Vec<String>,
    pub request: usize,
    pub items: Option<Vec<Selected>>,
}

// Sample output: {"t":"airdropsent","id":4,"ok":false,"code":"declined","reason":""}
pub(crate) fn sent_line(request: usize, code: &str, reason: &str) -> String {
    format!(
        r#"{{"t":"airdropsent","id":{},"ok":{},"code":"{}","reason":"{}"}}"#,
        request,
        code == "delivered",
        code,
        crate::json::escape(reason)
    )
}

fn read_events(
    stdout: impl std::io::Read,
    id: usize,
    total: usize,
    file: String,
    tx: Sender<OpMsg>,
) -> Option<(String, String)> {
    let mut result = None;
    airdrop::lines(stdout, airdrop::EVENT_LIMIT, |line| {
        if let Some((bytes, total_bytes)) = airdrop::progress(line) {
            let _ = tx.send(OpMsg::JobEntries {
                id,
                done: 0,
                total,
                file: file.clone(),
                bytes,
                total_bytes,
                item_bytes: bytes,
            });
        } else if airdrop::event(line, "sent").is_some() {
            result = Some(("delivered".into(), String::new()));
        } else if let Some(failed) = airdrop::failure(line) {
            result = Some(failed);
        }
    });
    result
}

pub(crate) fn run(
    program: Option<String>,
    id: usize,
    send: &Send,
    cancel: &AtomicBool,
    tx: &Sender<OpMsg>,
) -> (String, String) {
    if cancel.load(Ordering::Relaxed) {
        return ("cancelled".into(), String::new());
    }
    let Some(program) = program else {
        return ("missing".into(), String::new());
    };
    if !airdrop::is_peer(&send.peer) {
        return ("stale".into(), String::new());
    }
    let argv = airdrop::send_argv(&program, &send.peer, &send.paths);
    let mut command = crate::backend::locale::command(&*flea::bytename::text_name(&argv[0]));
    command
        .args(flea::bytename::args(&argv[1..]))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match session::spawn(&mut command) {
        Ok(child) => child,
        Err(error) => return ("failed".into(), crate::error::io_message(&error)),
    };
    let file = send
        .paths
        .first()
        .map(|p| p.rsplit('/').next().unwrap_or(p).to_string())
        .unwrap_or_default();
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let total = send.paths.len();
    let progress = tx.clone();
    let events = std::thread::spawn(move || {
        stdout.and_then(|stdout| read_events(stdout, id, total, file, progress))
    });
    let diagnostics = std::thread::spawn(move || {
        let mut reason = String::new();
        if let Some(stderr) = stderr {
            airdrop::lines(stderr, airdrop::DIAGNOSTIC_LIMIT, |line| {
                let why = airdrop::reason(line);
                if !why.is_empty() {
                    reason = why;
                }
            });
        }
        reason
    });
    let status = session::wait(child, cancel);
    let result = events.join().ok().flatten();
    let diagnostics = diagnostics.join().unwrap_or_default();
    match (status, result) {
        (Ok((status, _)), Some((code, reason))) if status.success() && code == "delivered" => {
            (code, reason)
        }
        (Ok((_, true)), _) => ("cancelled".into(), String::new()),
        (Ok((status, false)), Some((code, reason)))
            if (code == "delivered") == status.success() =>
        {
            (code, reason)
        }
        (Err(error), _) => ("failed".into(), crate::error::io_message(&error)),
        _ => ("failed".into(), diagnostics),
    }
}

// The failed job's sentence in the jobs list; backend job reasons are English, as LocalSend's "Send cancelled." is.
fn job_reason(code: &str, reason: &str) -> String {
    match code {
        _ if !reason.is_empty() => reason.to_string(),
        // The backend holds only the device's handle; the window's status line names the device.
        "declined" => "The device declined the files.".into(),
        "cancelled" => "Send cancelled.".into(),
        "missing" => "The bundled flea-airdrop executable is missing.".into(),
        _ => "AirDrop could not finish the transfer.".into(),
    }
}

pub(crate) fn background(
    id: usize,
    mut send: Send,
    cancel: std::sync::Arc<AtomicBool>,
    tx: Sender<OpMsg>,
) {
    let mut items = send.items.take();
    let (code, reason) = match check(id, &send.paths, &mut items, &cancel, &tx) {
        Ok(()) => run(airdrop::discover(), id, &send, &cancel, &tx),
        Err(_) if cancel.load(Ordering::Relaxed) => ("cancelled".into(), String::new()),
        // Only a changed selection asks for a new menu; a silent server says so itself.
        Err(error) if error.ends_with("reopen the menu.") => ("stale".into(), error),
        Err(error) => ("failed".into(), error),
    };
    let ok = code == "delivered";
    let _ = tx.send(OpMsg::JobDone {
        id,
        failed: if ok || code == "cancelled" {
            Vec::new()
        } else {
            super::failures(items.as_deref().unwrap_or_default())
        },
        error: if ok {
            String::new()
        } else {
            job_reason(&code, &reason)
        },
        line: sent_line(send.request, &code, &reason),
    });
}

#[cfg(test)]
#[path = "airdropsend_silent_tests.rs"]
mod silent_tests;
#[cfg(test)]
#[path = "airdropsend_tests.rs"]
mod tests;
