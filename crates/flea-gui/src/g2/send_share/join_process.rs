//! Host process actions keep their existing ordering and reply ownership on the originating pane.
use super::{
    super::{flux::SEND_TIMEOUT_SECS, flux_process},
    Action, Shell,
};
use crate::g2::send_share::seams::RunKind;
use gpui::{Context, Window};
use std::ffi::OsString;

impl Shell {
    // Says go to the footer; runs leave the UI thread and answer back on this side's sender.
    pub(crate) fn provider_actions(
        &mut self,
        side: usize,
        actions: Vec<Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.provider_actions_inner(side, actions, window, cx, false);
    }

    /// LocalSend's own captions belong to the card, not a duplicate footer line.
    pub(crate) fn provider_actions_card(
        &mut self,
        side: usize,
        actions: Vec<Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.provider_actions_inner(side, actions, window, cx, true);
    }

    fn provider_actions_inner(
        &mut self,
        side: usize,
        actions: Vec<Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
        card_owned: bool,
    ) {
        for action in actions {
            match action {
                Action::Say(text, error) => {
                    // Only the card's own dispatch captions are suppressed. Other providers keep
                    // their normal status_messages path, including errors held under the card.
                    if card_owned {
                        continue;
                    }
                    self.status_messages(cx, |messages, now| {
                        messages.say(
                            &text,
                            error,
                            "",
                            flea::ui_logic_status_feedback::status::Hint::None,
                            now,
                        );
                    });
                }
                // A send may run for minutes, so it waits on its own thread and answers through a channel.
                Action::Spawn(argv, failed) => {
                    let (done, outcome) = async_channel::bounded(1);
                    let sends = self.menu.providers.sends.clone();
                    std::thread::spawn(move || {
                        let _ = done.send_blocking(sends.send(&argv));
                    });
                    cx.spawn_in(window, async move |this, cx| {
                        if outcome.recv().await != Ok(true) {
                            let _ = this.update_in(cx, |shell, window, cx| {
                                shell.provider_actions(
                                    side,
                                    vec![Action::Say(failed, true)],
                                    window,
                                    cx,
                                );
                            });
                        }
                    })
                    .detach();
                }
                Action::Run(kind, argv) => self.provider_run(side, kind, argv, window, cx),
            }
        }
        cx.notify();
    }

    fn provider_run(
        &mut self,
        side: usize,
        kind: RunKind,
        argv: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let RunKind::FluxStatus(generation) = kind {
            self.flux_status_run(side, generation, argv, window, cx);
            return;
        }
        let limit = Limit::of(&kind);
        let refresh = matches!(kind, RunKind::TaildropStatus(_) | RunKind::DropboxStatus(_));
        cx.spawn_in(window, async move |this, cx| {
            let output = cx
                .background_executor()
                .spawn(async move { limit.run(&argv) })
                .await;
            let _ = this.update_in(cx, |shell, window, cx| {
                let catalog = shell.locale.catalog.clone();
                let sender = &mut shell.menu.providers.sides[side];
                let (started, code, stdout, stderr) = match &output {
                    Ok(out) => (
                        true,
                        exit_code(&out.status),
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr),
                    ),
                    Err(error) => (
                        // A helper given up at its bound did start, and its failure is said as such.
                        error.kind() == std::io::ErrorKind::TimedOut,
                        flux_process::capture_code(error),
                        "".into(),
                        error.to_string().into(),
                    ),
                };
                let actions = match kind {
                    RunKind::TaildropStatus(generation) => {
                        sender.taildrop_done(generation, code, &stdout, &stderr, &catalog)
                    }
                    RunKind::FluxStatus(_) => {
                        unreachable!("Flux status runs on its snapshot worker")
                    }
                    RunKind::FluxSend(label) => vec![Action::Say(
                        flea::ui_logic_send_share::share::flux_send_result(
                            &catalog, &label, code, &stderr,
                        ),
                        code != 0,
                    )],
                    RunKind::DropboxStatus(generation) => {
                        sender.dropbox_done(generation, code, &stdout, &stderr, &catalog)
                    }
                    RunKind::ShareLink => sender.sharelink_done(started, code, &stdout, &catalog),
                    RunKind::Clipboard => sender.clipboard_done(started && code == 0, &catalog),
                };
                shell.provider_actions(side, actions, window, cx);
                if refresh {
                    shell.provider_refresh(window, cx);
                }
            });
        })
        .detach();
    }
}

/// How long one helper may run and how much of its output is kept, so none can hold a worker or fill memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Limit {
    /// Its outcome alone, and what it says on stderr.
    Quiet(usize),
    Output(usize, usize),
    /// wl-copy leaves a server holding its pipes, so only its exit status is read.
    Exit(usize),
}

impl Limit {
    fn of(kind: &RunKind) -> Self {
        // Each status argv carries its own shorter timeout; this one also ends what a descendant holds open.
        const STATUS_SECS: usize = 30;
        const LINK_SECS: usize = 30;
        const COPY_SECS: usize = 5;
        match kind {
            RunKind::FluxSend(_) => Self::Quiet(SEND_TIMEOUT_SECS),
            RunKind::Clipboard => Self::Exit(COPY_SECS),
            RunKind::ShareLink => Self::Output(LINK_SECS, flux_process::SHORT_BYTES),
            RunKind::TaildropStatus(_) | RunKind::DropboxStatus(_) | RunKind::FluxStatus(_) => {
                Self::Output(STATUS_SECS, flux_process::STATUS_BYTES)
            }
        }
    }

    fn run(self, argv: &[String]) -> std::io::Result<std::process::Output> {
        match self {
            Self::Quiet(seconds) => flux_process::capture(argv, seconds, None),
            Self::Output(seconds, bytes) => flux_process::capture(argv, seconds, Some(bytes)),
            Self::Exit(seconds) => flux_process::exit(argv, seconds),
        }
    }
}

/// The sender's program and arguments in their exact bytes, its launcher alias resolved.
pub(in crate::g2::send_share) fn sender_args(argv: &[String]) -> std::io::Result<Vec<OsString>> {
    sender_args_with(argv, || {
        flea::taildrop_send::gui_sender(&crate::window::startup::binary())
            .inspect_err(|error| eprintln!("flea: {error}"))
    })
}

fn sender_args_with(
    argv: &[String],
    sender: impl FnOnce() -> std::io::Result<std::path::PathBuf>,
) -> std::io::Result<Vec<OsString>> {
    use flea::{bytename, taildrop_send};

    let Some((program, arguments)) = argv.split_first() else {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
    };
    let program = if program == taildrop_send::GUI_SENDER {
        sender()?.into_os_string()
    } else {
        bytename::text_path(program).as_ref().into()
    };
    let arguments = bytename::args(arguments);
    Ok(std::iter::once(program)
        .chain(arguments.map(Into::into))
        .collect())
}

// A signal death reads as 128 plus the signal, as a shell and ui/Taildrop.qml's exit code do.
pub(in crate::g2::send_share) fn exit_code(status: &std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .unwrap_or(-1)
}

#[cfg(test)]
#[path = "bfx_net_process_tests.rs"]
mod bfx_net_tests;

#[cfg(test)]
mod send_tests {
    use super::*;
    use flea::{bytename::ExactText, taildrop_send::GUI_SENDER};
    use std::ffi::OsStr;
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    #[test]
    fn gui_sender_uses_the_resolved_alias_and_keeps_the_resolver_error() {
        let argv = [GUI_SENDER.into(), "peer".into()];
        let alias = PathBuf::from("/tmp/flea-fixture/flea-taildrop-send");
        let command = sender_args_with(&argv, || Ok(alias.clone())).unwrap();
        assert_eq!(command, [alias.as_os_str(), OsStr::new("peer")]);

        let denied = sender_args_with(&argv, || {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "alias refused",
            ))
        })
        .unwrap_err();
        assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(denied.to_string(), "alias refused");
    }

    #[test]
    fn send_command_decodes_exact_program_and_argument_bytes() {
        let program = OsStr::from_bytes(b"/tmp/sender\xff");
        let argument = OsStr::from_bytes(b"/tmp/file\xfe");
        let command = sender_args(&[
            Path::new(program).exact_text().into_owned(),
            Path::new(argument).exact_text().into_owned(),
        ])
        .unwrap();
        assert_eq!(command, [program, argument]);
        assert_eq!(
            sender_args(&[]).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn l8_a_hung_or_flooding_helper_is_given_up() {
        let argv = |script: &str| ["sh", "-c", script].map(String::from).to_vec();
        let hung = Limit::Output(1, 64).run(&argv("sleep 600")).unwrap_err();
        assert_eq!(hung.kind(), io::ErrorKind::TimedOut);
        let flood = Limit::Output(20, 64).run(&argv("yes")).unwrap_err();
        assert_eq!(flood.kind(), io::ErrorKind::InvalidData);
        let copy = Limit::Exit(1).run(&argv("sleep 600")).unwrap_err();
        assert_eq!(copy.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn l8_a_clipboard_server_left_running_never_holds_the_copy() {
        let argv = ["sh", "-c", "sleep 20 & exit 0"].map(String::from);
        let started = std::time::Instant::now();
        let limit = Limit::of(&RunKind::Clipboard);
        assert_eq!(limit, Limit::Exit(5));
        assert!(limit.run(&argv).unwrap().status.success());
        assert!(started.elapsed() < std::time::Duration::from_secs(4));
    }
}
