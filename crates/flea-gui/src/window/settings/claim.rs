use crate::{
    g2::settings_pages::claim::{Claim, Udiskie},
    state::Shell,
};
#[cfg(test)]
use claim_probe::handlers;
use claim_probe::{off_thread, packaged, probe_handlers, probe_handlers_if_current};
use flea::ui_logic_settings_pages::{about::handler_name, rows::Role, Text};
use gpui::{Context, Window};
use std::{
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

#[path = "claim_probe.rs"]
mod claim_probe;

#[cfg(test)]
#[path = "claim_cli_r19_tests.rs"]
mod cli_r19_tests;
#[cfg(test)]
#[path = "claim_cli_r20_tests.rs"]
mod cli_r20_tests;
#[cfg(test)]
#[path = "claim_cli_r21_tests.rs"]
mod cli_r21_tests;
#[cfg(test)]
#[path = "claim_cli_r22_tests.rs"]
mod cli_r22_tests;
#[cfg(test)]
#[path = "claim_cli_r23_tests.rs"]
mod cli_r23_tests;
#[cfg(test)]
#[path = "claim_cli_r24_tests.rs"]
mod cli_r24_tests;
#[cfg(test)]
#[path = "claim_cli_r25_tests.rs"]
mod cli_r25_tests;
#[cfg(test)]
#[path = "claim_cli_tests.rs"]
mod cli_tests;
#[cfg(test)]
#[path = "claim_read_gen_b_tests.rs"]
mod read_gen_b_tests;
#[cfg(test)]
#[path = "claim_read_gen_tests.rs"]
mod read_gen_tests;
#[cfg(test)]
#[path = "claim_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "udiskie_shell_tests.rs"]
mod udiskie_shell_tests;
#[cfg(test)]
#[path = "udiskie_claim_tests.rs"]
mod udiskie_tests;

const CLAIM_TIMEOUT: Duration = Duration::from_secs(15);
const CLAIM_OUTPUT_MAX: usize = 64 * 1024;
fn unstarted(binary: &Path) -> (Text, Role) {
    let name = binary
        .file_name()
        .map(Path::new)
        .map_or_else(String::new, |name| name.display().to_string());
    let note = Text::args("settings.default.unstarted", vec![Text::data(name)]);
    (note, Role::Error)
}
/// What a failed run says for itself, or its exit code in `exited`'s words.
fn failed(stderr: &str, status: i32, exited: &'static str) -> (Text, Role) {
    let first = stderr
        .lines()
        .find_map(|s| s.strip_prefix("flea: "))
        .or_else(|| stderr.lines().find(|s| !s.trim().is_empty()));
    let note = first.map_or_else(
        || Text::args(exited, vec![Text::data(status.to_string())]),
        |s| Text::data(s.trim()),
    );
    (note, Role::Error)
}
pub(super) fn completed(mut claim: Claim, binary: PathBuf) -> Claim {
    let mut command = Command::new(&binary);
    command.arg("--default");
    if !claim.claiming {
        command.arg("off");
    }
    // The drive switch owns udiskie on its own, so this switch never rewrites its config.
    command
        .arg("--no-udiskie")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    match command.spawn() {
        Err(_) => claim.note = Some(unstarted(&binary)),
        Ok(child) => {
            let deadline = Instant::now() + CLAIM_TIMEOUT;
            match flea::child_output::capture_output(
                child,
                deadline,
                [CLAIM_OUTPUT_MAX, CLAIM_OUTPUT_MAX],
            ) {
                Err(err) => {
                    let (directory, trash, dock_unclaimed) = probe_handlers();
                    claim.handler = directory;
                    claim.trash_handler = trash;
                    claim.dock_default_unclaimed = dock_unclaimed;
                    claim.name = handler_name(&claim.handler);
                    let msg = if err.kind() != std::io::ErrorKind::TimedOut {
                        "flea --default output could not be read"
                    } else if claim.claiming {
                        "flea --default timed out"
                    } else {
                        "flea --default off timed out"
                    };
                    claim.note = Some((Text::data(msg), Role::Error));
                }
                Ok(output) => {
                    let status = output.status.code().unwrap_or(1);
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    let read = std::thread::spawn(probe_handlers);
                    let restart = output
                        .status
                        .success()
                        .then(|| std::thread::spawn(flea::chooser_startup::restart));
                    let (directory, trash, dock_unclaimed) = read.join().unwrap_or_default();
                    claim.handler = directory;
                    claim.trash_handler = trash;
                    claim.dock_default_unclaimed = dock_unclaimed;
                    claim.name = handler_name(&claim.handler);
                    let restarted = restart.is_none_or(|job| job.join().unwrap_or(false));
                    claim.note = if status == 3 {
                        claim.packaged = false;
                        Some((Text::Key("settings.default.uninstalled"), Role::Foreground))
                    } else if status != 0 {
                        Some(failed(&stderr, status, "settings.default.exited"))
                    } else if stderr.contains(
                        "no file chooser service is installed, so Flea could not become the file chooser",
                    ) {
                        Some((Text::Key("settings.default.partly"), Role::Foreground))
                    } else if !restarted {
                        Some((Text::Key("settings.default.portal"), Role::Foreground))
                    } else {
                        None
                    };
                }
            }
        }
    }
    claim.running = false;
    claim
}

pub(super) fn udiskie_completed(mut drive: Udiskie, binary: PathBuf) -> Udiskie {
    let mut command = Command::new(&binary);
    command.arg("--udiskie");
    if !drive.claiming {
        command.arg("off");
    }
    match command.output() {
        Err(_) => {
            drive.note = Some(unstarted(&binary));
        }
        Ok(output) => {
            let status = output.status.code().unwrap_or(1);
            // A failed restart exits non-zero after the config changed, so every run reads the file again.
            drive.facts = Some(flea::udiskierule::inspect());
            if status == 0 {
                let yourself = String::from_utf8_lossy(&output.stdout)
                    .contains(flea::udiskierule::RESTART_YOURSELF);
                drive.note = yourself.then_some((
                    Text::Key("settings.default.udiskie_restart"),
                    Role::Foreground,
                ));
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                drive.note = Some(failed(&stderr, status, "settings.default.udiskie_exited"));
            }
        }
    }
    drive.running = false;
    drive
}

fn complete_claim(claim: Claim, binary: PathBuf) -> Claim {
    let mut claim = completed(claim, binary);
    if claim.packaged {
        claim.packaged = packaged();
        claim.probed = true;
    }
    claim
}

impl Shell {
    pub(super) fn sync_settings_claim(&mut self, cx: &mut Context<Self>) {
        let claim = &self.settings.claim;
        if let Some(view) = &self.settings.panel {
            view.update(cx, |view, cx| {
                view.panel.facts.about.handler = claim.shown();
                view.panel.make_default = claim.rows();
                view.panel.rebuild();
                cx.notify();
            });
        }
    }

    fn start_settings_claim_reads(&mut self, window: &Window, cx: &mut Context<Self>) {
        let generation = self.settings.claim.read_generation;
        self.settings
            .about_read_latest
            .store(generation, Ordering::Release);
        let revision = self.settings.claim.revision;
        let latest = std::sync::Arc::clone(&self.settings.about_read_latest);
        // The entry probe lands on its own, while the row stays inert until handlers also settle.
        cx.spawn_in(window, async move |this, cx| {
            let packaged = cx
                .background_executor()
                .spawn(async move {
                    off_thread(move || {
                        (latest.load(Ordering::Acquire) == generation).then(packaged)
                    })
                    .await
                    .flatten()
                })
                .await;
            let Some(packaged) = packaged else { return };
            let _ = this.update(cx, |shell, cx| {
                let claim = &mut shell.settings.claim;
                if claim.apply_packaged(generation, revision, packaged) {
                    shell.sync_settings_claim(cx);
                }
            });
        })
        .detach();
        let latest = std::sync::Arc::clone(&self.settings.about_read_latest);
        cx.spawn_in(window, async move |this, cx| {
            let handlers = cx
                .background_executor()
                .spawn(async move {
                    off_thread(move || {
                        let (handler, trash, dock) =
                            probe_handlers_if_current(&latest, generation)?;
                        let name = handler_name(&handler);
                        Some((handler, trash, dock, name))
                    })
                    .await
                    .flatten()
                })
                .await;
            let Some((handler, trash, dock, name)) = handlers else {
                return;
            };
            let _ = this.update(cx, |shell, cx| {
                if shell
                    .settings
                    .claim
                    .apply_handlers(generation, revision, handler, trash, dock, name)
                {
                    shell.sync_settings_claim(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn ensure_settings_claim(&mut self, window: &Window, cx: &mut Context<Self>) {
        let about = self.settings.opened
            && self
                .settings
                .panel
                .as_ref()
                .is_some_and(|v| v.read(cx).panel.section == "about");
        if !about {
            self.settings.about_open = false;
            return;
        }
        if self.settings.about_open {
            return;
        }
        self.settings.about_open = true;
        self.settings_update(false, window, cx);
        let generation = self.settings.claim.begin_read();
        self.settings
            .about_read_latest
            .store(generation, Ordering::Release);
        self.sync_settings_claim(cx);
        if !self.settings.claim.running {
            self.start_settings_claim_reads(window, cx);
        }
        // A running switch reads the config itself when it finishes, so About never races it.
        if !self.settings.claim.udiskie.running {
            let drive_revision = self.settings.claim.udiskie.revision;
            cx.spawn_in(window, async move |this, cx| {
                let facts = cx
                    .background_executor()
                    .spawn(async { off_thread(flea::udiskierule::inspect).await })
                    .await;
                let Some(facts) = facts else { return };
                let _ = this.update(cx, |shell, cx| {
                    if shell.settings.claim.udiskie.revision != drive_revision {
                        return;
                    }
                    let drive = &mut shell.settings.claim.udiskie;
                    drive.facts = Some(facts);
                    // An old failure says nothing about the facts just read; a restart still owed stays.
                    drive.note.take_if(|(_, role)| *role == Role::Error);
                    shell.sync_settings_claim(cx);
                });
            })
            .detach();
        }
        // Package provenance runs independently so a slow pacman never keeps the default switch inert.
        let latest = std::sync::Arc::clone(&self.settings.about_read_latest);
        cx.spawn_in(window, async move |this, cx| {
            let prov = cx
                .background_executor()
                .spawn(async move {
                    off_thread(move || {
                        (latest.load(Ordering::Acquire) == generation)
                            .then(super::provenance::probe)
                    })
                    .await
                    .flatten()
                })
                .await;
            let Some((owner, package, standalone)) = prov else {
                return;
            };
            let _ = this.update(cx, |shell, cx| {
                if shell.settings.claim.read_generation != generation {
                    return;
                }
                shell.settings_owner(&owner, &package, standalone, cx);
            });
        })
        .detach();
    }

    pub(super) fn toggle_settings_claim(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.settings.claim.start().is_none() {
            return;
        }
        let claim = self.settings.claim.clone();
        let revision = claim.revision;
        self.sync_settings_claim(cx);
        let binary = crate::window::startup::binary();
        cx.spawn_in(window, async move |this, cx| {
            let Some(claim) = cx
                .background_executor()
                .spawn(async move { off_thread(move || complete_claim(claim, binary)).await })
                .await
            else {
                return;
            };
            let _ = this.update_in(cx, |shell, window, cx| {
                if shell.settings.claim.revision == revision {
                    let superseded = shell.settings.claim.land(claim);
                    shell.sync_settings_claim(cx);
                    if superseded && shell.settings.about_open {
                        shell.start_settings_claim_reads(window, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn toggle_settings_udiskie(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.settings.claim.udiskie.start().is_none() {
            return;
        }
        let drive = self.settings.claim.udiskie.clone();
        let revision = drive.revision;
        self.sync_settings_claim(cx);
        let binary = crate::window::startup::binary();
        cx.spawn_in(window, async move |this, cx| {
            let Some(drive) = cx
                .background_executor()
                .spawn(async move { off_thread(move || udiskie_completed(drive, binary)).await })
                .await
            else {
                return;
            };
            let _ = this.update(cx, |shell, cx| {
                if shell.settings.claim.udiskie.revision == revision {
                    shell.settings.claim.udiskie.land(drive);
                    shell.sync_settings_claim(cx);
                }
            });
        })
        .detach();
    }
}
