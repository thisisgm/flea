//! Host process actions keep their existing ordering and reply ownership on the originating pane.
use super::{
    super::{flux::SEND_TIMEOUT_SECS, flux_process},
    Action, Shell,
};
use crate::g2::send_share::seams::RunKind;
use gpui::{Context, Window};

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
                Action::Say(text, error) => self.opener_say(side, text, error, cx),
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

// A signal death reads as 128 plus the signal, as a shell and ui/Taildrop.qml's exit code do.
pub(in crate::g2::send_share) fn exit_code(status: &std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .or_else(|| status.signal().map(|signal| 128 + signal))
            .unwrap_or(-1)
    }
    #[cfg(not(unix))]
    {
        status.code().unwrap_or(-1)
    }
}

#[cfg(test)]
#[path = "bfx_net_process_tests.rs"]
mod bfx_net_tests;

#[cfg(test)]
mod send_tests {
    use super::*;
    use std::io;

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
