// LocalSend's headless CLI discovers devices and sends files for the backend.
#[path = "localsend_discovery.rs"]
mod discovery;
#[path = "localsend_ip.rs"]
mod interfaces;
#[path = "localsendtext.rs"]
mod localsendtext;
#[path = "localsend_process.rs"]
mod process;
#[path = "localsend_shelf.rs"]
pub(crate) mod shelf;
use localsendtext::{ip, not_discovered, port_held, send_error, transfer};
use process::Cli;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const DEFAULT_PORT: u16 = 53317;
const SEND_LIMIT: Duration = Duration::from_secs(45);
const STALL: Duration = Duration::from_secs(60);
const REDISCOVERY_DELAY: Duration = Duration::from_millis(250);
pub(super) const CANCELLED: &str = "Send cancelled.";
pub(super) const COMMAND: &str = "localsend-cli";

fn ephemeral(default_port: u16) -> io::Result<u16> {
    let listener = TcpListener::bind(("0.0.0.0", 0))?;
    let port = listener.local_addr()?.port();
    if port == default_port {
        // Hold the first socket until the new one has a different port.
        return Ok(TcpListener::bind(("0.0.0.0", 0))?.local_addr()?.port());
    }
    Ok(port)
}

fn pick_port(default_port: u16) -> io::Result<u16> {
    match TcpListener::bind(("0.0.0.0", default_port)) {
        Ok(_) => Ok(default_port),
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => ephemeral(default_port),
        Err(error) => Err(error),
    }
}

fn next_port(default_port: u16, port: Option<u16>) -> Result<u16, String> {
    port.map_or_else(|| pick_port(default_port), |_| ephemeral(default_port))
        .map_err(|error| {
            format!(
                "LocalSend could not choose a port: {}.",
                crate::error::io_message(&error)
            )
        })
}

fn cli(program: &str, default_port: u16, port: u16, args: &[String]) -> Result<Cli, String> {
    if port == default_port {
        return Cli::start(program, default_port, args);
    }
    let mut argv = vec!["--port".into(), port.to_string()];
    argv.extend_from_slice(args);
    Cli::start(program, default_port, &argv)
}

fn sending_to(target: &str) -> Vec<String> {
    if target.starts_with('-') {
        return vec!["send".into(), format!("--to={target}")];
    }
    vec!["send".into(), "--to".into(), target.into()]
}

fn check_argv_in(limit: usize, args: &[String], count: usize) -> Result<(), String> {
    let decoded: Vec<_> = args.iter().map(|a| flea::bytename::text_name(a)).collect();
    flea::argbudget::fits_raw_in(limit, decoded.iter().map(|s| s.as_bytes()))
        .then_some(())
        .ok_or_else(|| format!("LocalSend cannot send {count} files at once because the file list is too long."))
}

pub(super) fn send_cancelled(
    name: &str,
    address: &str,
    paths: &[String],
    cancel: &AtomicBool,
) -> Result<(), String> {
    let program = super::providers::localsend_command()?;
    drive(
        &program,
        DEFAULT_PORT,
        name,
        address,
        paths,
        SEND_LIMIT,
        cancel,
    )
}

fn drive(
    program: &str,
    default_port: u16,
    name: &str,
    address: &str,
    paths: &[String],
    limit: Duration,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if paths.is_empty() {
        return Err("LocalSend was given nothing to send.".into());
    }
    if let Some(folder) = paths.iter().find(|p| flea::bytename::view(p).is_dir()) {
        let leaf = flea::bytename::view(folder)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| folder.clone());
        return Err(format!(
            "{leaf} is a folder, and LocalSend sends only files."
        ));
    }
    let target = if address.is_empty() {
        name.to_owned()
    } else {
        let ip = ip(address).ok_or("LocalSend was given an invalid device address.")?;
        if ip.is_unspecified() {
            return Err("LocalSend was given an invalid device address.".into());
        }
        ip.to_string()
    };
    let mut args = sending_to(&target);
    args.push("--".into());
    args.extend_from_slice(paths);
    // Reserve room for an alternate --port 65535 retry so a busy default port cannot trip E2BIG.
    let fixed = flea::argbudget::raw_arg_bytes(flea::bytename::view(program).as_os_str().as_bytes())
        + flea::argbudget::raw_arg_bytes(b"--port")
        + flea::argbudget::raw_arg_bytes(b"65535");
    check_argv_in(flea::argbudget::available_bytes(fixed), &args, paths.len())?;

    let deadline = Instant::now() + limit;
    let mut retry_port = None;
    let mut retried_port = false;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        let port = next_port(default_port, retry_port.take())?;
        let mut child = cli(program, default_port, port, &args)?;
        let mut watch = Watch::default();
        let mut event = None;
        loop {
            if cancel.load(Ordering::Relaxed) {
                child.interrupt();
                return Err(CANCELLED.into());
            }
            let status = child.poll(|line| {
                if let Some((text, moving)) = transfer(line, name) {
                    if moving {
                        watch.see(text);
                    } else {
                        event = Some(text.to_owned());
                    }
                }
            })?;
            if let Some(status) = status {
                // Headless localsend-cli 1.19 send --to exits 0 only on SendEnded { success: true }, and nonzero on decline, block, PIN, rate-limit or upload errors.
                if status.success() {
                    return Ok(());
                }
                let error = child.error.as_deref();
                if !retried_port && error.is_some_and(port_held) {
                    retry_port = Some(port);
                    retried_port = true;
                    break;
                }
                // Older callers send an alias alone. Keep looking for an absent device until their send deadline.
                if address.is_empty() && event.is_none() && error.is_some_and(not_discovered) {
                    let left = deadline.saturating_duration_since(Instant::now());
                    std::thread::sleep(left.min(REDISCOVERY_DELAY));
                    if Instant::now() < deadline {
                        break;
                    }
                }
                return Err(send_error(name, error, event.as_deref()));
            }
            if let Some(late) = watch.late(name, deadline) {
                child.interrupt();
                return Err(late);
            }
        }
    }
}

#[derive(Default)]
struct Watch {
    moved: Option<(String, Instant)>,
}

impl Watch {
    // Sample input: "12.5 MB / 209.7 MB".
    fn see(&mut self, progress: &str) {
        let Some((moved, _)) = progress.split_once(" / ") else {
            return;
        };
        let nonzero = moved
            .split_whitespace()
            .next()
            .and_then(|amount| amount.parse::<f64>().ok())
            .is_some_and(|amount| amount > 0.0);
        if nonzero && self.moved.as_ref().is_none_or(|(last, _)| last != moved) {
            self.moved = Some((moved.to_owned(), Instant::now()));
        }
    }

    fn late(&self, name: &str, deadline: Instant) -> Option<String> {
        match &self.moved {
            None if Instant::now() >= deadline => {
                Some(format!("{name} did not accept the transfer."))
            }
            Some((_, at)) if at.elapsed() >= STALL => {
                Some(format!("{name} stopped receiving the transfer."))
            }
            _ => None,
        }
    }
}

pub(super) fn request(
    out: &mut impl io::Write,
    ops: &mut super::opsdispatch::Ops,
    op: String,
    name: String,
    address: String,
    paths: Vec<String>,
    id: usize,
) {
    if op != "send" {
        discovery::request(id, ops.tx.clone());
        return;
    }
    let job = ops.claim_id();
    ops.jobs.submit(
        out,
        job,
        super::jobwork::Spec {
            kind: "send",
            label: "Sending",
            target: None,
        },
        super::jobwork::Work::Send {
            peer: address,
            name,
            paths,
            request: id,
            selection: None,
            transport: super::jobwork::SendTransport::LocalSend,
        },
        &ops.detached,
        &ops.tx,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn background(
    id: usize,
    peer: String,
    name: String,
    paths: Vec<String>,
    request: usize,
    selection: Option<Vec<super::menu_actions::Selected>>,
    cancel: std::sync::Arc<AtomicBool>,
    tx: std::sync::mpsc::Sender<super::opsreq::OpMsg>,
) {
    super::jobwork::taildropsend::report_total_bytes(id, &paths, &cancel, &tx);
    let items = selection.unwrap_or_else(|| super::jobwork::capture(&paths));
    let source_paths: Vec<_> = paths.iter().map(flea::bytename::exact).collect();
    let result = super::menu_actions::validate_sources(Some(&items), &source_paths)
        .and_then(|()| send_cancelled(&name, &peer, &paths, &cancel));
    let error = result.err().unwrap_or_default();
    let line = format!(
        r#"{{"t":"localsendsent","id":{},"ok":{},"reason":"{}"}}"#,
        request,
        error.is_empty(),
        crate::json::escape(&error)
    );
    let _ = tx.send(super::opsreq::OpMsg::JobDone {
        id,
        failed: if error.is_empty() {
            Vec::new()
        } else {
            super::jobwork::failures(&items)
        },
        error,
        line,
    });
}

#[cfg(test)]
#[path = "localsend_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "localsend_lifecycle_tests.rs"]
mod lifecycle;
