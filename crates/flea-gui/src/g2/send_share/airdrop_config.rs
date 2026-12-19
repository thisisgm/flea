//! CLI status and configuration run off the window thread in request order.
use super::airdrop_join::plugin_enabled;
use crate::state::Shell;
use flea::ui_logic_send_share::airdrop as cli;
use gpui::{Context, Window};
use std::process::{Command, Stdio};

pub(super) fn capture(argv: &[String]) -> std::io::Result<(i32, String)> {
    let mut child = Command::new(flea::bytename::text_name(&argv[0]))
        .args(flea::bytename::args(&argv[1..]))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut answer = String::new();
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("AirDrop stdout was closed"))?;
    cli::lines(stdout, cli::EVENT_LIMIT, |line| {
        answer.clear();
        answer.push_str(line);
    });
    Ok((child.wait()?.code().unwrap_or(-1), answer))
}

impl Shell {
    pub(super) fn airdrop_settings_probe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.airdrop_page(cx);
        if plugin_enabled(self) {
            self.airdrop_query(Vec::new(), true, window, cx);
        }
    }

    pub(super) fn airdrop_config(
        &mut self,
        folder: Option<&str>,
        audience: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut args = vec!["config".into(), "set".into()];
        if let Some(folder) = folder {
            args.extend(["--dir".into(), folder.into()]);
        }
        if let Some(audience) = audience {
            args.extend(["--audience".into(), audience.into()]);
        }
        self.airdrop_query(args, false, window, cx);
    }

    pub(super) fn airdrop_query(
        &mut self,
        args: Vec<String>,
        settings: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let air = &mut self.menu.providers.airdrop;
        air.status_gen += 1;
        let generation = air.status_gen;
        let known = air.program.clone();
        let (done, next) = async_channel::bounded::<()>(1);
        let before = air.config_io.replace(next);
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn(async move {
                    if let Some(before) = before {
                        let _ = before.recv().await;
                    }
                    let program = if known.is_empty() || settings {
                        cli::discover().unwrap_or_default()
                    } else {
                        known
                    };
                    let downloads = super::airdrop_join::downloads();
                    let mut words: Vec<_> = args.iter().map(String::as_str).collect();
                    if words.is_empty() {
                        words.push("status");
                    }
                    let reply = (!program.is_empty())
                        .then(|| capture(&cli::query_argv(&program, &words)))
                        .transpose();
                    drop(done);
                    (program, reply, downloads)
                })
                .await;
            let _ = this.update_in(cx, |shell, window, cx| {
                let air = &mut shell.menu.providers.airdrop;
                if air.status_gen != generation {
                    return;
                }
                air.downloads = answer.2;
                match answer.1 {
                    Ok(Some((0, text))) => {
                        if let Some(status) = cli::status(&text) {
                            let was_external = air.external_receiver();
                            air.status = Some(status);
                            if was_external && !air.on() {
                                let acts = air.quiet();
                                let side = shell.focus_side;
                                shell.airdrop_acts(side, acts, window, cx);
                            }
                        }
                    }
                    Ok(Some((_, text))) => {
                        if let Some((_, why)) = cli::failure(&text) {
                            let said = cli::radio_failed(&shell.locale.catalog, &why);
                            let side = shell.focus_side;
                            shell.airdrop_acts(
                                side,
                                vec![super::airdrop::Act::Say(said, true)],
                                window,
                                cx,
                            );
                        }
                    }
                    Ok(None) | Err(_) => {}
                }
                if settings && plugin_enabled(shell) {
                    let status = shell.menu.providers.airdrop.status.take();
                    shell.airdrop_update_settings(&answer.0, window, cx);
                    shell.menu.providers.airdrop.status = status;
                    shell.airdrop_page(cx);
                } else {
                    shell.airdrop_page(cx);
                    shell.provider_refresh(window, cx);
                    shell.airdrop_watch(window, cx);
                }
            });
        })
        .detach();
    }
}
