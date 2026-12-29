use super::{Ask, Batch, Options, Turn, MAGICK};
use crate::backend::archivework::{
    failure_message, run_boxed_cancellable_capped, Work, SANDBOX_MISSING,
};
use crate::backend::fontinfo::cache::MAX_PNG_BYTES;
use crate::backend::opsreq::op_err;
use crate::backend::{child, convert, jail, sandbox};
use crate::error::{from_io, FleaError};
use flea::bytename::ExactText as _;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const WORKER: &str = "/flea-font-worker";
const INPUT: &str = "/flea-font-input";
const OUTPUT: &str = "/flea-font-output";
pub(super) const OUTPUT_LEAF: &str = "images";
const CPU_SECS: u32 = 5;
const MEMORY_BYTES: u64 = 512 * 1024 * 1024;
const JOB_WAIT: Duration = Duration::from_secs(15);
const CANCEL_STEP: Duration = Duration::from_millis(25);

pub(super) fn argv(ask: &Ask, options: &Options, text: &str, batch: Batch) -> Vec<String> {
    let (kind, inks) = match batch {
        Batch::Sample => ("sample", String::new()),
        _ => (options.specimen.name(), options.specimen.inks_csv()),
    };
    let mut args = vec![
        WORKER.to_owned(),
        "--font-specimen-worker".to_owned(),
        INPUT.to_owned(),
        OUTPUT.to_owned(),
        kind.to_owned(),
        options.slot.name().to_owned(),
        ask.fg.clone(),
        ask.sizes_csv(),
        inks,
        text.to_owned(),
    ];
    if !matches!(batch, Batch::Sample) {
        if let Some(px) = options.code_size {
            args.push(px.to_string());
        }
        if let Some(scale) = options.raster_scale {
            args.push(format!("scale={scale}"));
        }
    }
    args
}

pub(super) fn run(
    inner: &[String],
    font: &Path,
    work: &mut Work,
    native_job: Option<(&File, Batch)>,
    turn: Turn,
) -> Result<(), FleaError> {
    if turn.superseded() {
        return Err(op_err("font", "", "cancelled"));
    }
    match native_job {
        Some((input, batch)) => native(inner, &work.dir.join(OUTPUT_LEAF), input, batch, turn),
        None => legacy(inner, font, work, turn),
    }
}

fn legacy(inner: &[String], font: &Path, work: &mut Work, turn: Turn) -> Result<(), FleaError> {
    if !convert::available() {
        return Err(op_err("font", MAGICK, "ImageMagick is not installed"));
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let watch = {
        let cancel = Arc::clone(&cancel);
        std::thread::spawn(move || {
            let deadline = Instant::now() + JOB_WAIT;
            while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                done_rx.recv_timeout(CANCEL_STEP)
            {
                if turn.superseded() || Instant::now() >= deadline {
                    cancel.store(true, Ordering::Relaxed);
                    break;
                }
            }
        })
    };
    let result = run_boxed_cancellable_capped("font", inner.to_vec(), font, work, &cancel);
    let _ = done_tx.send(());
    let _ = watch.join();
    result
}

fn boxed(inner: &[String], exe: &Path, outputs: &[PathBuf]) -> Vec<String> {
    let mut full = vec![
        sandbox::PRLIMIT.to_owned(),
        format!("--cpu={CPU_SECS}"),
        format!("--as={MEMORY_BYTES}"),
        format!("--fsize={MAX_PNG_BYTES}"),
        sandbox::BWRAP.to_owned(),
    ];
    let flags = sandbox::bwrap_flags();
    // This worker loads no font database or delegates, so only the runtime needs to be visible.
    let mut rest = flags.as_slice();
    while let [flag, tail @ ..] = rest {
        if let ["--ro-bind", "/etc", "/etc", next @ ..] = rest {
            rest = next;
        } else if let ["--tmpfs", "/tmp", next @ ..] = rest {
            rest = next;
        } else {
            full.push((*flag).to_owned());
            rest = tail;
        }
    }
    full.extend(["--ro-bind-try", "/etc/ld.so.cache", "/etc/ld.so.cache"].map(str::to_owned));
    full.extend([
        "--ro-bind".to_owned(),
        exe.exact_text().into_owned(),
        WORKER.to_owned(),
    ]);
    // Plain binds of /proc/self/fd/N resolve back to host paths without checking
    // identity after the mount. Require fd binds (Bubblewrap 0.10+) to check it.
    full.extend(["--ro-bind-fd", "0", INPUT, "--dir", OUTPUT].map(str::to_owned));
    // Only pre-created files in this job's private directory are writable.
    for (index, output) in outputs.iter().enumerate() {
        full.extend([
            "--bind".to_owned(),
            output.exact_text().into_owned(),
            format!("{OUTPUT}/{index}.png"),
        ]);
    }
    full.extend(
        [
            "--remount-ro",
            "/",
            "--remount-ro",
            "/dev",
            "--chdir",
            OUTPUT,
        ]
        .map(str::to_owned),
    );
    full.extend_from_slice(inner);
    sandbox::add_status(&mut full, inner.len());
    full
}

fn start(
    inner: &[String],
    exe: &Path,
    input: &File,
    outputs: &[PathBuf],
) -> std::io::Result<jail::Jailed> {
    let input = input.try_clone()?;
    jail::spawn_jailed(&boxed(inner, exe, outputs), |command| {
        // Bubblewrap consumes the input descriptor when it mounts the font.
        command
            .stdin(Stdio::from(input))
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    })
}

fn native(
    inner: &[String],
    out: &Path,
    input: &File,
    batch: Batch,
    turn: Turn,
) -> Result<(), FleaError> {
    if !sandbox::available() {
        return Err(op_err("font", WORKER, SANDBOX_MISSING));
    }
    let exe = std::env::current_exe().map_err(|e| from_io("font", WORKER, &e))?;
    let outputs: Vec<_> = (0..batch.count())
        .map(|i| out.join(format!("{i}.png")))
        .collect();
    for output in &outputs {
        File::create_new(output).map_err(|err| from_io("font", OUTPUT, &err))?;
    }
    let deadline = Instant::now() + JOB_WAIT;
    let mut jailed =
        start(inner, &exe, input, &outputs).map_err(|err| from_io("font", WORKER, &err))?;
    loop {
        let now = Instant::now();
        if turn.superseded() || now >= deadline {
            jail::kill_tree(&mut jailed);
            return Err(op_err(
                "font",
                WORKER,
                if turn.superseded() {
                    "cancelled"
                } else {
                    "the font renderer timed out"
                },
            ));
        }
        // Wake as soon as the specimen lands. The short deadline only bounds cancellation lag.
        let status = match child::wait_for_exit(&jailed.child, deadline.min(now + CANCEL_STEP)) {
            child::Woke::Exited => jailed.child.wait(),
            child::Woke::Deadline => continue,
            child::Woke::Failed(err) => Err(err),
        };
        match status {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => {
                return Err(op_err(
                    "font",
                    WORKER,
                    &failure_message("font", &status, ""),
                ))
            }
            Err(err) => {
                jail::kill_tree(&mut jailed);
                return Err(from_io("font", WORKER, &err));
            }
        }
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
