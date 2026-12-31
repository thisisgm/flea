use crate::{
    g2::settings_pages::claim::{Claim, Udiskie},
    state::Shell,
};
use flea::ui_logic_settings_pages::{about::handler_name, rows::Role, Text};
use gpui::{Context, Window};
use std::{
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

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
#[path = "claim_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "udiskie_shell_tests.rs"]
mod udiskie_shell_tests;
#[cfg(test)]
#[path = "udiskie_claim_tests.rs"]
mod udiskie_tests;

// DefaultClaim.qml readBusy/readAgain: a claim's fresh read waits for the outstanding About read.
static READ: Mutex<()> = Mutex::new(());
const CLAIM_TIMEOUT: Duration = Duration::from_secs(15);
const CLAIM_OUTPUT_MAX: usize = 64 * 1024;

fn query_handler(mime: &str) -> String {
    let mut command = Command::new("xdg-mime");
    command
        .args(["query", "default", mime])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    let Ok(child) = command.spawn() else {
        return String::new();
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    flea::child_output::capture(child, deadline, 64 * 1024, &mut [0; 4096])
        .ok()
        .filter(|(_, status)| status.success())
        .map(|(stdout, _)| String::from_utf8_lossy(&stdout).trim().into())
        .unwrap_or_default()
}

fn handlers() -> (String, String) {
    let _one = READ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    (
        query_handler("inode/directory"),
        query_handler("x-scheme-handler/trash"),
    )
}
fn packaged() -> bool {
    let home = std::env::var_os("XDG_DATA_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")));
    let dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .chain(std::env::split_paths(&dirs))
        .any(|dir| {
            dir.join("applications")
                .join(crate::g2::settings_pages::claim::DESKTOP)
                .is_file()
        })
}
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
                    let (directory, trash) = handlers();
                    claim.handler = directory;
                    claim.trash_handler = trash;
                    claim.name = handler_name(&claim.handler);
                    let msg = if err.kind() == std::io::ErrorKind::TimedOut {
                        if claim.claiming {
                            "flea --default timed out"
                        } else {
                            "flea --default off timed out"
                        }
                    } else {
                        "flea --default output could not be read"
                    };
                    claim.note = Some((Text::data(msg), Role::Error));
                }
                Ok(output) => {
                    let status = output.status.code().unwrap_or(1);
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    let read = std::thread::spawn(handlers);
                    let restart = output
                        .status
                        .success()
                        .then(|| std::thread::spawn(flea::chooser_startup::restart));
                    let (directory, trash) = read.join().unwrap_or_default();
                    claim.handler = directory;
                    claim.trash_handler = trash;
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

    pub(super) fn ensure_settings_claim(&mut self, window: &Window, cx: &mut Context<Self>) {
        let about = self.settings.opened
            && self
                .settings
                .panel
                .as_ref()
                .is_some_and(|view| view.read(cx).panel.section == "about");
        if !about {
            self.settings.about_open = false;
            return;
        }
        if self.settings.about_open {
            return;
        }
        self.settings.about_open = true;
        self.settings_update(false, window, cx);
        let revision = self.settings.claim.revision;
        // The entry probe lands on its own, so a handler read still out never keeps the row from About.
        cx.spawn_in(window, async move |this, cx| {
            let packaged = cx.background_executor().spawn(async { packaged() }).await;
            let _ = this.update(cx, |shell, cx| {
                if shell.settings.claim.revision != revision {
                    return;
                }
                shell.settings.claim.packaged = packaged;
                shell.settings.claim.probed = true;
                shell.sync_settings_claim(cx);
            });
        })
        .detach();
        // A running switch reads the config itself when it finishes, so About never races it.
        if !self.settings.claim.udiskie.running {
            let drive_revision = self.settings.claim.udiskie.revision;
            cx.spawn_in(window, async move |this, cx| {
                let facts = cx
                    .background_executor()
                    .spawn(async { flea::udiskierule::inspect() })
                    .await;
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
        cx.spawn_in(window, async move |this, cx| {
            let (handler, trash_handler, name, (owner, package, standalone)) = cx
                .background_executor()
                .spawn(async {
                    let (handler, trash_handler) = handlers();
                    let name = handler_name(&handler);
                    (handler, trash_handler, name, super::provenance::probe())
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                shell.settings_owner(&owner, &package, standalone, cx);
                if shell.settings.claim.revision == revision {
                    shell.settings.claim.handler = handler;
                    shell.settings.claim.trash_handler = trash_handler;
                    shell.settings.claim.name = name;
                }
                shell.sync_settings_claim(cx);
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
            let claim = cx
                .background_executor()
                .spawn(async move { completed(claim, binary) })
                .await;
            let _ = this.update(cx, |shell, cx| {
                if shell.settings.claim.revision == revision {
                    shell.settings.claim.land(claim);
                    shell.sync_settings_claim(cx);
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
            let drive = cx
                .background_executor()
                .spawn(async move { udiskie_completed(drive, binary) })
                .await;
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
