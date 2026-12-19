//! Receiving choices reconcile ownership independently of the queued Settings status reads.
use super::airdrop::{Act, RadioStart};
use super::airdrop_config::{capture_query, ConfigChange};
use super::airdrop_shared::Seen;
use crate::state::Shell;
use flea::ui_logic_send_share::airdrop::{self as cli, Status};
use gpui::{Context, Window};

pub(super) struct ReceiveEdit {
    audience: Option<&'static str>,
    folder: Option<String>,
    fallback: String,
}

impl Shell {
    pub(crate) fn airdrop_receiving(
        &mut self,
        audience: &'static str,
        folder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if audience == "off" {
            self.airdrop_off(window, cx);
        } else {
            self.airdrop_edit(Some(audience), None, folder, window, cx);
        }
    }

    pub(super) fn airdrop_reconfigure(
        &mut self,
        folder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.airdrop_config(ConfigChange::Folder(folder), window, cx);
        self.airdrop_edit(None, Some(folder), folder, window, cx);
    }

    fn airdrop_off(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let air = &mut self.menu.providers.airdrop;
        let acts = air.turn_off();
        let check_owner = acts.is_empty() && !air.transitioning();
        self.airdrop_acts(self.focus_side, acts, window, cx);
        if !check_owner {
            return;
        }
        self.airdrop_probe(false, window, cx, |shell, seen, window, cx| {
            let Some(seen) = seen else { return };
            let air = &mut shell.menu.providers.airdrop;
            let mut acts = air.look(seen);
            if air.on() {
                acts.extend(air.turn_off());
                shell.airdrop_acts(shell.focus_side, acts, window, cx);
                return;
            }
            shell.airdrop_receiver_probe(window, cx, |shell, seen, live, window, cx| {
                let air = &mut shell.menu.providers.airdrop;
                let mut acts = air.look(seen);
                air.observe_receiver(seen, live);
                acts.extend(air.turn_off());
                shell.airdrop_acts(shell.focus_side, acts, window, cx);
            });
        });
    }

    fn airdrop_edit(
        &mut self,
        audience: Option<&'static str>,
        folder: Option<&str>,
        fallback: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let air = &mut self.menu.providers.airdrop;
        if let Some(edit) = &mut air.edit {
            edit.audience = audience.or(edit.audience);
            if let Some(folder) = folder {
                edit.folder = Some(folder.into());
            }
            return;
        }
        air.next_request();
        air.edit = Some(ReceiveEdit {
            audience,
            folder: folder.map(str::to_string),
            fallback: fallback.into(),
        });
        self.airdrop_receiver_probe(window, cx, |shell, seen, live, window, cx| {
            let air = &mut shell.menu.providers.airdrop;
            let Some(edit) = air.edit.take() else { return };
            let mut acts = air.look(seen);
            let (old_audience, old_folder) = air.receive_settings(seen, live.as_ref());
            let saved = live.as_ref().and_then(|status| {
                status
                    .configured_dir
                    .starts_with('/')
                    .then_some(status.configured_dir.clone())
            });
            air.observe_receiver(seen, live);
            let active = air.on() || air.requested_on();
            let side = shell.focus_side;
            if air.on()
                && edit.folder.is_none()
                && edit.audience.is_some()
                && edit.audience == old_audience
            {
                acts.push(Act::Refresh);
                shell.airdrop_acts(side, acts, window, cx);
                return;
            }
            let folder = edit
                .folder
                .or(old_folder)
                .or_else(|| air.queries.pending_dir.clone())
                .or_else(|| saved.clone())
                .or_else(|| air.queries.configured_dir().map(str::to_owned))
                .unwrap_or(edit.fallback);
            if active {
                acts.extend(air.turn_off());
            }
            shell.airdrop_acts(side, acts, window, cx);
            if let Some(audience) = edit.audience {
                shell.airdrop_config(ConfigChange::Audience(audience, saved), window, cx);
            }
            if active || edit.audience.is_some() {
                let air = &mut shell.menu.providers.airdrop;
                air.audience = edit.audience.or(old_audience);
                if active {
                    air.start = RadioStart::Restart;
                }
                shell.airdrop_turn_on(side, &folder, window, cx);
            }
        });
    }

    pub(super) fn airdrop_stop_done(
        &mut self,
        reply: std::io::Result<Option<(i32, String)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ok = matches!(&reply, Ok(Some((0, text)))
        if cli::event(text, "receiver_state").is_some_and(|doc| {
            doc.get("state").and_then(flea::jsondoc::Json::as_str) == Some("stopped")
        }));
        let air = &mut self.menu.providers.airdrop;
        let again = air.external_stopped(ok);
        let side = self.focus_side;
        if !ok {
            let reason = match reply {
                Ok(Some((_, text))) => cli::failure(&text).map(|(_, why)| why),
                Err(error) => Some(error.to_string()),
                Ok(None) => None,
            };
            let said = cli::radio_failed(&self.locale.catalog, &reason.unwrap_or_default());
            self.airdrop_acts(side, vec![Act::Say(said, true)], window, cx);
            self.airdrop_status(false, window, cx);
        } else if let Some(folder) = again {
            self.airdrop_turn_on(side, &folder, window, cx);
        }
        self.airdrop_page(cx);
    }

    fn airdrop_receiver_probe(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &Seen, Option<Status>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.airdrop_probe(false, window, cx, move |shell, seen, window, cx| {
            let Some(seen) = seen else { return };
            let before = seen.clone();
            let air = &shell.menu.providers.airdrop;
            let (asks, epoch, program) = (air.asks, air.teardown_epoch, air.program.clone());
            cx.spawn_in(window, async move |this, cx| {
                let live = cx
                    .background_executor()
                    .spawn(receiver_status(program))
                    .await;
                let _ = this.update_in(cx, |shell, window, cx| {
                    if shell.menu.providers.airdrop.asks == asks {
                        shell.airdrop_probe(false, window, cx, move |shell, seen, window, cx| {
                            let Some(seen) = seen else { return };
                            if shell.menu.providers.airdrop.teardown_epoch != epoch
                                || before.owner_changed(seen)
                            {
                                // The former receiver may still have answered the status probe.
                                shell.airdrop_receiver_probe(window, cx, then);
                            } else {
                                then(shell, seen, live, window, cx);
                            }
                        });
                    }
                });
            })
            .detach();
        });
    }
}

async fn receiver_status(program: String) -> Option<Status> {
    let program = if program.is_empty() {
        cli::discover()?
    } else {
        program
    };
    let (code, text) = capture_query(program, vec!["status".into(), "--receiver-only".into()])
        .await
        .ok()?;
    if code != 0 {
        return None;
    }
    cli::status(&text)
}
