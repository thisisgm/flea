//! Flux CLI capture limits and the worker that returns a parsed menu snapshot.
use super::{flux::status, join::process::exit_code, picker::STATUS_TIMEOUT_SECS};
use crate::state::Shell;
use flea::{child_output, ui_logic_send_share::flux};
use gpui::{Context, Window};
use std::{
    io,
    os::unix::process::CommandExt,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

const STATUS_BYTES: usize = 4 * 1024 * 1024;
pub(super) const SHORT_BYTES: usize = 256 * 1024;

pub(super) fn capture(
    argv: &[String],
    seconds: usize,
    stdout: Option<usize>,
) -> io::Result<Output> {
    let deadline = Instant::now() + Duration::from_secs(seconds as u64);
    let (program, args) = argv.split_first().ok_or(io::ErrorKind::InvalidInput)?;
    let child = Command::new(flea::bytename::text_path(program).as_ref())
        .args(flea::bytename::args(args))
        .stdin(Stdio::null())
        .stdout(if stdout.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()?;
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
