use super::{Peer, Taildrop};
use crate::i18n::I18n;
use crate::tui::words::Text;
use crate::tui::{cwd, model::Model};
use flea::taildrop_send;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const STOCK_QUIT_TIMEOUT: Duration = Duration::from_secs(15);
const STOCK_WAIT_STEP: Duration = Duration::from_millis(50);

impl Taildrop {
    pub fn send(&mut self, peer: &Peer, paths: &[String]) -> io::Result<()> {
        self.send_using(peer, paths, || {
            taildrop_send::command(&peer.address, paths)
                .map_err(|error| send_failure(&peer.label, error.to_string()))
        })
    }
    pub(super) fn send_using(
        &mut self,
        peer: &Peer,
        paths: &[String],
        command: impl FnOnce() -> io::Result<Command>,
    ) -> io::Result<()> {
        if self.child.is_some() {
            return Err(io::Error::other(Text::Key("tui.taildrop.busy")));
        }
        if paths.is_empty()
            || paths
                .iter()
                .any(|path| !std::path::Path::new(path).is_absolute())
        {
            return Err(io::Error::other(Text::Key("tui.taildrop.absolute")));
        }
        let mut command = command()?;
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let stock = std::path::Path::new(command.get_program())
            .file_name()
            .is_some_and(|name| name == taildrop_send::STOCK);
        if stock {
            // The restored terminal may send SIGINT to Flea's foreground group while it waits.
            command.process_group(0);
        }
        self.child = Some(command.spawn().map_err(|error| {
            let cause = format!(
                "{}: {}",
                command.get_program().to_string_lossy(),
                crate::error::io_message(&error)
            );
            send_failure(&peer.label, cause)
        })?);
        self.stock_send = stock;
        self.sending = Some(peer.label.clone());
        self.sent = None;
        self.outcome = None;
        Ok(())
    }
    fn finish_stock_send(&mut self, i18n: &I18n, report: &mut impl Write, timeout: Duration) {
        if !std::mem::take(&mut self.stock_send) {
            return;
        }
        let Some(label) = self.sending.take() else {
            return;
        };
        let Some(mut child) = self.child.take() else {
            return;
        };
        let status = child.try_wait().and_then(|status| match status {
            Some(status) => Ok(status),
            None => {
                let _ = writeln!(report, "{}", Text::Key("tui.taildrop.busy").render(i18n));
                let _ = report.flush();
                wait_for_stock_send(&mut child, timeout)
            }
        });
        if status.is_err() {
            let _ = flea::procsignal::signal_group(child.id() as i32, flea::forkjail::SIGKILL);
            let _ = child.kill();
            let _ = child.wait();
        }
        let (Ok(text) | Err(text)) = send_outcome(label, status);
        let _ = writeln!(report, "{}", text.render(i18n));
    }
}

fn wait_for_stock_send(child: &mut Child, timeout: Duration) -> io::Result<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(remaining.min(STOCK_WAIT_STEP));
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
    }
}

// The caller has restored the terminal. Only the stock sender needs its outcome reported here.
pub(in crate::tui) fn finish_quit(
    model: Model,
    options: &cwd::Options,
    clean: bool,
    report: &mut impl Write,
) -> io::Result<i32> {
    finish_quit_with_timeout(model, options, clean, report, STOCK_QUIT_TIMEOUT)
}

pub(super) fn finish_quit_with_timeout(
    mut model: Model,
    options: &cwd::Options,
    clean: bool,
    report: &mut impl Write,
    timeout: Duration,
) -> io::Result<i32> {
    model
        .taildrop
        .finish_stock_send(&model.i18n, report, timeout);
    let directory = model.last_directory.take();
    let chosen = model.chosen.take();
    let no_cwd = model.no_cwd;
    drop(model);
    options.finish(directory.as_deref(), chosen.as_deref(), clean, no_cwd)
}

pub(super) fn send_outcome(label: String, status: io::Result<ExitStatus>) -> Result<Text, Text> {
    let cause = match status {
        Ok(status) if status.success() => {
            return Ok(Text::Args("tui.taildrop.sent", vec![label.into()]))
        }
        Ok(status) => status.to_string(),
        Err(error) => crate::error::io_message(&error),
    };
    Err(Text::Args(
        "tui.taildrop.failed",
        vec![label.into(), cause.into()],
    ))
}

fn send_failure(label: &str, cause: String) -> io::Error {
    io::Error::other(Text::Args(
        "jobs.taildrop.reason",
        vec![Text::Args(
            "tui.taildrop.failed",
            vec![label.to_string().into(), cause.into()],
        )],
    ))
}
