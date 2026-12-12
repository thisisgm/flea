use super::{Peer, Taildrop};
use crate::i18n::I18n;
use crate::tui::words::Text;
use flea::taildrop_send;
use std::io;
use std::process::{Command, ExitStatus, Stdio};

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
        self.child = Some(command.spawn().map_err(|error| {
            let cause = format!(
                "{}: {}",
                command.get_program().to_string_lossy(),
                crate::error::io_message(&error)
            );
            send_failure(&peer.label, cause)
        })?);
        self.stock_send = std::path::Path::new(command.get_program())
            .file_name()
            .is_some_and(|name| name == taildrop_send::STOCK);
        self.sending = Some(peer.label.clone());
        self.sent = None;
        self.outcome = None;
        Ok(())
    }
    // The stock sender has no desktop notification, so wait after restoring the terminal.
    pub(in crate::tui) fn finish_stock_send(&mut self, i18n: &I18n) {
        if let Some(outcome) = self.stock_send_outcome() {
            let text = match outcome {
                Ok(text) | Err(text) => text,
            };
            eprintln!("{}", text.render(i18n));
        }
    }

    pub(super) fn stock_send_outcome(&mut self) -> Option<Result<Text, Text>> {
        if !self.stock_send {
            return None;
        }
        let label = self.sending.take()?;
        let status = self.child.take()?.wait();
        Some(send_outcome(label, status))
    }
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
