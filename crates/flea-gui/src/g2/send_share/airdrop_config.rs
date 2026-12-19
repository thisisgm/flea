//! CLI status has one running read and one pending read; mutating commands run in request order.
use super::airdrop::Act;
use super::airdrop_shared::Probe;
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

#[derive(Default)]
pub(super) struct Queries {
    pub(super) generation: u64,
    pub(super) reading: bool,
    pub(super) pending_dir: Option<String>,
    configured_dir: String,
    write_generation: u64,
    pending: Option<StatusQuery>,
    writes: Option<async_channel::Receiver<()>>,
}

impl Queries {
    pub(super) fn configured_dir(&self) -> Option<&str> {
        self.configured_dir
            .starts_with('/')
            .then_some(self.configured_dir.as_str())
    }
}

struct StatusQuery {
    generation: u64,
    settings: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusSample {
    Current,
    Stopping,
    Crossed { stopping: bool },
}

impl Shell {
    pub(super) fn airdrop_settings_probe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.airdrop_page(cx);
        if self.settings.plugins.airdrop_enabled {
            self.airdrop_status(true, window, cx);
        }
    }

    pub(super) fn airdrop_status(
        &mut self,
        settings: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let air = &mut self.menu.providers.airdrop;
        air.queries.generation += 1;
        let generation = air.queries.generation;
        if air.queries.reading {
            let settings = settings
                || air
                    .queries
                    .pending
                    .as_ref()
                    .is_some_and(|query| query.settings);
            air.queries.pending = Some(StatusQuery {
                generation,
                settings,
            });
        } else {
            self.airdrop_read(
                StatusQuery {
                    generation,
                    settings,
                },
                window,
                cx,
            );
        }
    }

    fn airdrop_read(&mut self, query: StatusQuery, window: &mut Window, cx: &mut Context<Self>) {
        let air = &mut self.menu.providers.airdrop;
        air.queries.reading = true;
        let known = air.program.clone();
        let before = air.queries.writes.clone();
        let probe = air.shared.probe();
        let shared_io = air.shared.io.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (program, downloads, reply, sample) = cx
                .background_executor()
                .spawn(async move {
                    if let Some(before) = before {
                        let _ = before.recv().await;
                    }
                    let program = if known.is_empty() {
                        cli::discover().unwrap_or_default()
                    } else {
                        known
                    };
                    let downloads = super::airdrop_join::downloads();
                    let (reply, sample) = if program.is_empty() {
                        (Ok(None), StatusSample::Current)
                    } else {
                        status_snapshot(
                            probe,
                            shared_io,
                            capture_query(program.clone(), vec!["status".into()]),
                        )
                        .await
                    };
                    (program, downloads, reply, sample)
                })
                .await;
            let _ = this.update_in(cx, |shell, window, cx| {
                let air = &mut shell.menu.providers.airdrop;
                air.queries.reading = false;
                air.downloads = downloads;
                let pending = air.queries.pending.take();
                let refresh_settings = query.settings && shell.settings.plugins.airdrop_enabled;
                if refresh_settings {
                    air.facts(&program);
                }
                if shell.menu.providers.airdrop.queries.generation == query.generation {
                    shell.airdrop_status_done(query.generation, None, reply, sample, window, cx);
                }
                if refresh_settings {
                    shell.airdrop_update_settings(window, cx);
                }
                if let Some(pending) = pending
                    .filter(|p| p.generation == shell.menu.providers.airdrop.queries.generation)
                {
                    shell.airdrop_read(pending, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn airdrop_config(
        &mut self,
        folder: &str,
        audience: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut args = vec!["config".into(), "set".into(), "--dir".into(), folder.into()];
        if let Some(audience) = audience {
            args.extend(["--audience".into(), audience.into()]);
        }
        self.airdrop_write_config(args, Some(folder), window, cx);
    }

    pub(super) fn airdrop_stop_receiver(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu.providers.airdrop.queries.pending = None;
        self.airdrop_write_config(vec!["receive".into(), "stop".into()], None, window, cx);
    }

    fn airdrop_write_config(
        &mut self,
        args: Vec<String>,
        folder: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let air = &mut self.menu.providers.airdrop;
        air.queries.generation += 1;
        let generation = air.queries.generation;
        let write = folder.map(|folder| {
            air.queries.write_generation += 1;
            air.queries.pending_dir = Some(folder.to_owned());
            air.queries.write_generation
        });
        let program = air.program.clone();
        let probe = air.shared.probe();
        let shared_io = air.shared.io.clone();
        let (done, next) = async_channel::bounded::<()>(1);
        // A config write also reads D-Bus status, which must not delay Off.
        let before = write.and_then(|_| air.queries.writes.replace(next));
        cx.spawn_in(window, async move |this, cx| {
            let (reply, sample) = cx
                .background_executor()
                .spawn(async move {
                    if let Some(before) = before {
                        let _ = before.recv().await;
                    }
                    let command = capture_write(program, args, cli::discover);
                    if write.is_some() {
                        status_snapshot(probe, shared_io, command).await
                    } else {
                        (command.await.map(Some), StatusSample::Stopping)
                    }
                })
                .await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if write.is_none() {
                    let ok = matches!(&reply, Ok(Some((0, text)))
                    if cli::event(text, "receiver_state").is_some_and(|doc| {
                        doc.get("state").and_then(flea::jsondoc::Json::as_str) == Some("stopped")
                    }));
                    let air = &mut shell.menu.providers.airdrop;
                    let again = air.external_stopped(ok);
                    let side = shell.focus_side;
                    if !ok {
                        let reason = match reply {
                            Ok(Some((_, text))) => cli::failure(&text).map(|(_, why)| why),
                            Err(error) => Some(error.to_string()),
                            Ok(None) => None,
                        };
                        let said =
                            cli::radio_failed(&shell.locale.catalog, &reason.unwrap_or_default());
                        shell.airdrop_acts(side, vec![Act::Say(said, true)], window, cx);
                        shell.airdrop_status(false, window, cx);
                    } else if let Some(folder) = again {
                        shell.airdrop_turn_on(side, &folder, window, cx);
                    }
                    shell.airdrop_page(cx);
                } else {
                    shell.airdrop_status_done(generation, write, reply, sample, window, cx);
                }
            });
            // Reconcile saved folders in write order, even if Off invalidated receiver status.
            drop(done);
        })
        .detach();
    }

    fn airdrop_status_done(
        &mut self,
        generation: u64,
        write: Option<u64>,
        reply: std::io::Result<Option<(i32, String)>>,
        sample: StatusSample,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let air = &mut self.menu.providers.airdrop;
        if write == Some(air.queries.write_generation) {
            air.queries.pending_dir = None;
        }
        let fresh = air.queries.generation == generation;
        let side = self.focus_side;
        let mut acts = Vec::new();
        match reply {
            Ok(Some((0, text))) if fresh || write.is_some() => {
                if let Some(mut status) = cli::status(&text) {
                    // A crossed read can sample saved and live folders on opposite sides of a restart.
                    if write.is_some() || !matches!(sample, StatusSample::Crossed { .. }) {
                        air.queries
                            .configured_dir
                            .clone_from(&status.configured_dir);
                    }
                    if fresh {
                        let was_external = air.external_receiver();
                        status.receiving &= sample == StatusSample::Current && !air.transitioning();
                        if status.receiving {
                            air.adapter.readiness = cli::Readiness::Ready;
                        }
                        air.status = Some(status);
                        if was_external && !air.on() {
                            acts = air.quiet();
                        }
                    }
                }
            }
            Ok(Some((code, text))) if code != 0 => {
                if let Some((_, why)) = cli::failure(&text) {
                    acts.push(Act::Say(
                        cli::radio_failed(&self.locale.catalog, &why),
                        true,
                    ));
                }
            }
            Err(error) if write.is_some() => acts.push(Act::Say(
                cli::radio_failed(&self.locale.catalog, &error.to_string()),
                true,
            )),
            _ => {}
        }
        acts.push(Act::Refresh);
        self.airdrop_acts(side, acts, window, cx);
        // A new read samples the replacement owner's config. Requeue only on an observed change.
        if write.is_none() && matches!(sample, StatusSample::Crossed { stopping: false }) {
            self.airdrop_status(false, window, cx);
        }
    }
}

// The CLI reply can describe a receiver that stopped or was replaced during the command.
async fn status_snapshot(
    probe: Probe,
    shared_io: Option<async_channel::Receiver<()>>,
    command: impl std::future::Future<Output = std::io::Result<(i32, String)>>,
) -> (std::io::Result<Option<(i32, String)>>, StatusSample) {
    if let Some(before) = shared_io {
        let _ = before.recv().await;
    }
    let before = probe.seen();
    let reply = command.await.map(Some);
    let after = probe.seen();
    let sample = if before.owner_changed(&after) {
        StatusSample::Crossed {
            stopping: after.stopping,
        }
    } else if before.stopping || after.stopping {
        StatusSample::Stopping
    } else {
        StatusSample::Current
    };
    (reply, sample)
}

pub(super) async fn active_receiver(program: String) -> Option<cli::Status> {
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

async fn capture_write(
    program: String,
    args: Vec<String>,
    discover: impl FnOnce() -> Option<String>,
) -> std::io::Result<(i32, String)> {
    let program = if program.is_empty() {
        discover().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "flea-airdrop was not found")
        })?
    } else {
        program
    };
    capture_query(program, args).await
}

// A command can block on D-Bus while another command needs to stop the receiver.
async fn capture_query(program: String, args: Vec<String>) -> std::io::Result<(i32, String)> {
    let (result, read) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let words: Vec<_> = args.iter().map(String::as_str).collect();
        let _ = result.try_send(capture(&cli::query_argv(&program, &words)));
    });
    read.recv().await.map_err(std::io::Error::other)?
}

#[cfg(test)]
#[path = "airdrop_config_tests.rs"]
mod tests;
