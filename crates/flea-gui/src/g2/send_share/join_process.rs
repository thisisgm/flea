//! Host process actions keep their existing ordering and reply ownership on the originating pane.
use super::{
    super::{flux::SEND_TIMEOUT_SECS, flux_process},
    Action, Shell,
};
use crate::g2::send_share::seams::RunKind;
use gpui::{Context, Window};
use std::process::{Command, Stdio};

impl Shell {
    // Says go to the footer; runs leave the UI thread and answer back on this side's sender.
    pub(in crate::g2::send_share) fn provider_actions(
        &mut self,
        side: usize,
        actions: Vec<Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for action in actions {
            match action {
                Action::Say(text, error) => {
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
                    std::thread::spawn(move || {
                        let _ = done.send_blocking(send_waits(&argv));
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
        let kind_is_clipboard = kind == RunKind::Clipboard;
        let flux_send = matches!(kind, RunKind::FluxSend(_));
        let refresh = matches!(kind, RunKind::TaildropStatus(_) | RunKind::DropboxStatus(_));
        cx.spawn_in(window, async move |this, cx| {
            let output = cx
                .background_executor()
                .spawn(async move {
                    if flux_send {
                        return flux_process::capture(&argv, SEND_TIMEOUT_SECS, None);
                    }
                    let mut command = subprocess(&argv);
                    command.stdin(Stdio::null());
                    // wl-copy leaves a server holding its stdout, so only its exit status is read.
                    if kind_is_clipboard {
                        command.stdout(Stdio::null()).stderr(Stdio::null());
                    }
                    command.output()
                })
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
                        false,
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

/// Blocking until the sender ends, which a large file makes minutes.
pub(in crate::g2::send_share) fn send_waits(argv: &[String]) -> bool {
    let status = send_command(argv).and_then(|mut command| {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
    });
    status.is_ok_and(|status| status.success())
}

fn send_command(argv: &[String]) -> std::io::Result<Command> {
    send_command_with(argv, || {
        flea::taildrop_send::gui_sender(&crate::window::startup::binary())
            .inspect_err(|error| eprintln!("flea: {error}"))
    })
}

fn send_command_with(
    argv: &[String],
    sender: impl FnOnce() -> std::io::Result<std::path::PathBuf>,
) -> std::io::Result<Command> {
    use flea::{bytename, taildrop_send};

    let Some((program, arguments)) = argv.split_first() else {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
    };
    let mut command = if program == taildrop_send::GUI_SENDER {
        Command::new(sender()?)
    } else {
        Command::new(bytename::text_path(program).as_ref())
    };
    command.args(bytename::args(arguments));
    Ok(command)
}

fn subprocess(argv: &[String]) -> Command {
    let mut command = Command::new(argv.first().map_or("", String::as_str));
    command.args(argv.iter().skip(1));
    command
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
        let command = send_command_with(&argv, || Ok(alias.clone())).unwrap();
        assert_eq!(command.get_program(), alias.as_os_str());
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["peer"]);

        let denied = send_command_with(&argv, || {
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
        let command = send_command(&[
            Path::new(program).exact_text().into_owned(),
            Path::new(argument).exact_text().into_owned(),
        ])
        .unwrap();
        assert_eq!(command.get_program(), program);
        assert_eq!(command.get_args().collect::<Vec<_>>(), [argument]);
        assert_eq!(
            send_command(&[]).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}
