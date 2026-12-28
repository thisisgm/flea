//! Flux CLI capture limits and the worker that returns a parsed menu snapshot.
use super::{flux::status, join::process::exit_code, picker::STATUS_TIMEOUT_SECS};
use crate::state::Shell;
use flea::{child_output, ui_logic_send_share::flux};
use gpui::{Context, Window};
use std::{
    io,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};
#[cfg(unix)]
use std::os::unix::process::CommandExt;

pub(super) const STATUS_BYTES: usize = 4 * 1024 * 1024;
pub(super) const SHORT_BYTES: usize = 256 * 1024;

/// Runs a command for its exit status alone; one still running at the bound is killed.
pub(super) fn exit(argv: &[String], seconds: usize) -> io::Result<Output> {
    let deadline = Instant::now() + Duration::from_secs(seconds as u64);
    let child = command(argv)?.spawn()?;
    child_output::capture_output(child, deadline, [0, 0])
}

/// The command in its own process group, silent until a caller opens a pipe.
fn command(argv: &[String]) -> io::Result<Command> {
    let (program, args) = argv.split_first().ok_or(io::ErrorKind::InvalidInput)?;
    let mut command = Command::new(flea::bytename::text_path(program).as_ref());
    command
        .args(flea::bytename::args(args))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    command.process_group(0);
    Ok(command)
}

pub(super) fn capture(
    argv: &[String],
    seconds: usize,
    stdout: Option<usize>,
) -> io::Result<Output> {
    let deadline = Instant::now() + Duration::from_secs(seconds as u64);
    let mut command = command(argv)?;
    if stdout.is_some() {
        command.stdout(Stdio::piped());
    }
    let child = command.stderr(Stdio::piped()).spawn()?;
    child_output::capture_output(child, deadline, [stdout.unwrap_or_default(), SHORT_BYTES])
}

pub(super) fn capture_code(error: &io::Error) -> i32 {
    if error.kind() == io::ErrorKind::TimedOut {
        124
    } else {
        -1
    }
}

pub(super) fn read_status(argv: &[String]) -> flux::Status {
    match capture(argv, STATUS_TIMEOUT_SECS, Some(STATUS_BYTES)) {
        Ok(out) => status(
            std::str::from_utf8(&out.stdout).unwrap_or_default(),
            exit_code(&out.status),
            &String::from_utf8_lossy(&out.stderr),
        ),
        Err(error) => status("", capture_code(&error), &error.to_string()),
    }
}

impl Shell {
    pub(super) fn flux_status_run(
        &mut self,
        side: usize,
        generation: u64,
        argv: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            let snapshot = cx
                .background_executor()
                .spawn(async move {
                    debug_assert!(!executor.is_main_thread());
                    read_status(&argv)
                })
                .await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if let Some(actions) =
                    shell.menu.providers.sides[side].flux_done(generation, snapshot)
                {
                    shell.provider_actions(side, actions, window, cx);
                    shell.provider_refresh(window, cx);
                }
            });
        })
        .detach();
    }
}
