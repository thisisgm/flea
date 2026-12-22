//! CLI status has one running read and one pending read; mutating commands run in request order.
use super::airdrop::{Act, Radio};
use super::airdrop_run::capture;
use super::airdrop_shared::{Probe, Seen};
use super::join::now_ms;
use crate::state::Shell;
use flea::ui_logic_send_share::airdrop as cli;
use gpui::{Context, Window};

#[derive(Default)]
pub(super) struct Queries {
    pub(super) generation: u64,
    pub(super) reading: bool,
    pub(super) pending_dir: Option<String>,
    configured_dir: String,
    saved_owner: Option<Seen>,
    pub(super) reconcile_saved: bool,
    write_generation: u64,
    saved_generation: u64,
    pending: Option<StatusQuery>,
    read_permit: Option<async_channel::Sender<()>>,
    writes: Option<async_channel::Receiver<()>>,
}

impl Queries {
    pub(super) fn disable(&mut self) {
        self.reconcile_saved = false;
        self.pending = None;
        self.read_permit = None;
    }

    pub(super) fn reconcile(&mut self, changed: bool, seen: &Seen) -> bool {
        self.reconcile_saved |= changed;
        if seen.stopping
            || self
                .saved_owner
                .as_ref()
                .is_some_and(|owner| owner.owner_changed(seen))
        {
            self.saved_owner = None;
        }
        !seen.stopping && std::mem::take(&mut self.reconcile_saved) && self.saved_owner.is_none()
    }

    pub(super) fn configured_dir(&self) -> Option<&str> {
        self.configured_dir
            .starts_with('/')
            .then_some(self.configured_dir.as_str())
    }
}

struct StatusQuery {
    generation: u64,
    settings: bool,
    reconcile: bool,
}

impl StatusQuery {
    fn is_needed(&self, generation: u64) -> bool {
        self.reconcile || self.generation == generation
    }
}

#[derive(Default)]
struct StatusSample {
    after: Seen,
    unstable: bool,
}

pub(super) enum ConfigChange<'a> {
    Folder(&'a str),
    Audience(&'a str, Option<String>),
    Stop,
}

enum StatusUpdate {
    Read,
    Folder(u64),
    Audience(u64, Option<String>),
}

impl Shell {
    pub(super) fn airdrop_status(
        &mut self,
        settings: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.plugins.airdrop_enabled {
            return;
        }
        let air = &mut self.menu.providers.airdrop;
        air.queries.generation += 1;
        let generation = air.queries.generation;
        let pending = air.queries.pending.take();
        let query = StatusQuery {
            generation,
            settings: settings || pending.as_ref().is_some_and(|query| query.settings),
            reconcile: pending.is_some_and(|query| query.reconcile),
        };
        if air.queries.reading {
            air.queries.pending = Some(query);
        } else {
            self.airdrop_read(query, window, cx);
        }
    }

    pub(super) fn airdrop_reconcile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.airdrop_status(false, window, cx);
        if let Some(query) = &mut self.menu.providers.airdrop.queries.pending {
            query.reconcile = true;
        }
    }

    fn airdrop_read(&mut self, query: StatusQuery, window: &mut Window, cx: &mut Context<Self>) {
        let air = &mut self.menu.providers.airdrop;
        air.queries.reading = true;
        let (active, permit) = async_channel::bounded(1);
        air.queries.read_permit = Some(active);
        // The read waits for the writes already queued at dispatch.
        let dispatched = air.queries.generation;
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
                        (Ok(None), StatusSample::default())
                    } else {
                        status_snapshot(probe, shared_io, async {
                            if permit.is_closed() {
                                return Err(std::io::ErrorKind::Interrupted.into());
                            }
                            capture_query(program.clone(), vec!["status".into()]).await
                        })
                        .await
                    };
                    (program, downloads, reply, sample)
                })
                .await;
            let _ = this.update_in(cx, |shell, window, cx| {
                let air = &mut shell.menu.providers.airdrop;
                air.queries.read_permit = None;
                air.downloads = downloads;
                // Off invalidates radio fields; newer queries and saved samples supersede the saved folder.
                let newer_read = air
                    .queries
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.is_needed(air.queries.generation));
                let save = !newer_read && air.queries.saved_generation <= dispatched;
                let refresh_settings = query.settings && shell.settings.plugins.airdrop_enabled;
                if refresh_settings {
                    air.facts(&program);
                }
                if save || air.queries.generation == query.generation {
                    shell.airdrop_status_done(
                        query.generation,
                        StatusUpdate::Read,
                        reply,
                        sample,
                        window,
                        cx,
                    );
                }
                if refresh_settings {
                    shell.airdrop_update_settings(window, cx);
                }
                let queries = &mut shell.menu.providers.airdrop.queries;
                queries.reading = false;
                if let Some(pending) = queries
                    .pending
                    .take()
                    .filter(|p| p.is_needed(queries.generation))
                {
                    shell.airdrop_read(pending, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn airdrop_config(
        &mut self,
        change: ConfigChange<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let air = &mut self.menu.providers.airdrop;
        air.queries.generation += 1;
        let generation = air.queries.generation;
        let (words, update) = match change {
            ConfigChange::Folder(folder) => {
                air.queries.write_generation += 1;
                air.queries.saved_generation = generation;
                air.queries.pending_dir = Some(folder.to_owned());
                (
                    vec!["config", "set", "--dir", folder],
                    Some(StatusUpdate::Folder(air.queries.write_generation)),
                )
            }
            ConfigChange::Audience(audience, saved) => (
                vec!["config", "set", "--audience", audience],
                Some(StatusUpdate::Audience(air.queries.write_generation, saved)),
            ),
            ConfigChange::Stop => {
                air.queries.pending = air.queries.pending.take().filter(|query| query.reconcile);
                (vec!["receive", "stop"], None)
            }
        };
        let args = words.into_iter().map(str::to_owned).collect();
        let program = air.program.clone();
        let probe = air.shared.probe();
        let shared_io = air.shared.io.clone();
        let (done, next) = async_channel::bounded::<()>(1);
        // A config write also reads D-Bus status, which must not delay Off.
        let before = update
            .as_ref()
            .and_then(|_| air.queries.writes.replace(next));
        let configure = update.is_some();
        cx.spawn_in(window, async move |this, cx| {
            let (reply, sample) = cx
                .background_executor()
                .spawn(async move {
                    if let Some(before) = before {
                        let _ = before.recv().await;
                    }
                    let command = capture_write(program, args, cli::discover);
                    if configure {
                        status_snapshot(probe, shared_io, command).await
                    } else {
                        (command.await.map(Some), StatusSample::default())
                    }
                })
                .await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if let Some(update) = update {
                    shell.airdrop_status_done(generation, update, reply, sample, window, cx);
                } else {
                    shell.airdrop_stop_done(reply, window, cx);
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
        update: StatusUpdate,
        reply: std::io::Result<Option<(i32, String)>>,
        sample: StatusSample,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let air = &mut self.menu.providers.airdrop;
        let read = matches!(update, StatusUpdate::Read);
        if matches!(update, StatusUpdate::Folder(write) if write == air.queries.write_generation) {
            air.queries.pending_dir = None;
        }
        let fresh = air.queries.generation == generation;
        let save = air.queries.pending_dir.is_none()
            && (read
                || matches!(update, StatusUpdate::Audience(write, _) if write == air.queries.write_generation));
        let mut recheck = read
            || (save
                && matches!(&update, StatusUpdate::Audience(_, Some(dir))
                if dir != &air.queries.configured_dir));
        // An active owner holds the exclusive lock and is not stopping, even if a pre-claim probe saw the lock before state was written.
        let stopping = sample.after.stopping && air.radio == Radio::Off;
        let mut acts = Vec::new();
        match reply {
            Ok(Some((0, text))) => {
                if let Some(mut status) = cli::status(&text) {
                    recheck |= save && status.configured_dir != air.queries.configured_dir;
                    // A read crossing teardown can sample saved and live folders from different runs.
                    if matches!(update, StatusUpdate::Folder(_)) || (save && !sample.unstable) {
                        air.queries
                            .configured_dir
                            .clone_from(&status.configured_dir);
                        if read {
                            air.queries.saved_owner = Some(sample.after);
                        }
                        if matches!(update, StatusUpdate::Audience(..)) {
                            air.queries.saved_generation = generation;
                        }
                    }
                    if fresh && !matches!(update, StatusUpdate::Audience(..)) {
                        let settled = !sample.unstable && !air.transitioning();
                        status.receiving &= settled;
                        status.radio_on &= settled;
                        if status.receiving {
                            air.adapter.readiness = cli::Readiness::Ready;
                        }
                        air.status = Some(status);
                        if !air.sendable() {
                            acts = air.quiet();
                        } else if air.idle_radio() && air.browse_failed_ms.is_none() {
                            // The menu can open before its status answers, and nothing watches this radio.
                            acts = air.browse(now_ms());
                        }
                    }
                }
            }
            Ok(Some((_, text))) if fresh || !read => {
                if let Some((_, why)) = cli::failure(&text) {
                    acts.push(Act::Say(
                        cli::radio_failed(&self.locale.catalog, &why),
                        true,
                    ));
                }
            }
            Err(error) if !read => acts.push(Act::Say(
                cli::radio_failed(&self.locale.catalog, &error.to_string()),
                true,
            )),
            _ => {}
        }
        if recheck && sample.unstable && self.settings.plugins.airdrop_enabled {
            air.queries.saved_owner = None;
            air.queries.reconcile_saved = stopping;
            if !stopping {
                acts.push(Act::ReconcileFolder);
            }
        }
        acts.push(Act::Refresh);
        self.airdrop_acts(self.focus_side, acts, window, cx);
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
    let unstable = before.owner_changed(&after) || before.stopping || after.stopping;
    (reply, StatusSample { after, unstable })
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
pub(super) async fn capture_query(
    program: String,
    args: Vec<String>,
) -> std::io::Result<(i32, String)> {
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
