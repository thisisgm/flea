use crate::gui;
use crate::runfile;
use crate::tearoff;
use crate::thp;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[path = "open_selection.rs"]
mod selection;
pub use selection::open_selected;

// The exit statuses ui/Opener.qml reads. 0 is a successful handoff and needs no name.
pub const FAILED: i32 = 2;
pub const IS_DIRECTORY: i32 = 3;

#[derive(Debug)]
pub struct Refusal {
    pub code: i32,
    message: &'static str,
    pub key: &'static str,
}

impl Refusal {
    pub fn report(self) -> i32 {
        eprintln!("flea: {}", self.message);
        self.code
    }
}

type Outcome = Result<i32, Refusal>;

// Missing, unreadable and swapped files all end here, so the sentence names no cause.
const UNOPENED: Refusal = Refusal {
    code: FAILED,
    message: "that file could not be opened, check that it still exists",
    key: "tui.model.could_not_open_selected_file",
};
pub const PROGRAM_REFUSAL_KEY: &str = "dialogs.file.run.title";
const PROGRAM: Refusal = Refusal {
    code: FAILED,
    message: "that file is a program, so it was not opened",
    key: PROGRAM_REFUSAL_KEY,
};

// xdg-open's generic mode runs the handler in the foreground, so a still-running child is a handoff.
const XDG_HANDOFF_BOUND: Duration = Duration::from_secs(2);
const XDG_HANDOFF_POLL: Duration = Duration::from_millis(25);

// Canonical, so a file named --output=/etc/x cannot be read as a flag by the child.
fn resolved(path: &str) -> Option<PathBuf> {
    std::fs::canonicalize(flea::bytename::text_path(path)).ok()
}

// The environment every program Flea starts carries: huge pages back on, Qt's own pin, driver exclusion and theme dropped, the tear-off hand-off kept to its window. runfile.rs reuses this.
pub fn prepare(child: &mut Command) {
    flea::qscrash::restore(child);
    // The setting is inherited across exec, so this is the last point that can hand it back.
    thp::enable();
    // The display-GPU pin and the driver exclusion are Qt's alone, and only this launcher's own are dropped.
    flea::vulkan_env::restore(child);
    // The platform theme Flea traded for its own startup is Qt's alone too, and is handed back here.
    gui::restore_platform_theme(child);
    // The tear-off hand-off belongs to the one window a tear-off starts, never to a program it opens.
    tearoff::drop_env(child);
}

// Only the window's CLI path asks the card. Other callers choose how to show a refusal.
pub fn open(path: &str) -> Outcome {
    open_inner(path, false, &[])
}

// The window's own entrance: a program asks once on the run card instead of reaching a handler.
pub fn open_ask(path: &str) -> i32 {
    open_inner(path, true, &[]).unwrap_or_else(Refusal::report)
}

// The ordered image handoff shares every first-target run decision with a single open.
pub fn open_many(paths: &[String]) -> i32 {
    match paths.first() {
        Some(path) if paths.len() == 1 => open_ask(path),
        Some(path) => open_inner(path, true, paths).unwrap_or_else(Refusal::report),
        None => FAILED,
    }
}

// gio open is the OEM route: it asks the desktop database, so Terminal=true is honoured; see AGENTS.md "Opening a file".
fn open_inner(path: &str, ask: bool, images: &[String]) -> Outcome {
    let target = resolved(path).ok_or(UNOPENED)?;
    if target.is_dir() {
        return Ok(IS_DIRECTORY);
    }
    // A FIFO, socket or device is never a program and never blocks here: it skips the snapshot and the run decision and opens the way it always did.
    if !target.is_file() {
        return open_normally(&target, ask, &[]);
    }
    // One open for the kind and the identity together, so a swap between them cannot pair two files.
    let opened = crate::runid::snapshot(&target).ok_or(UNOPENED)?;
    // A program asks once on the run card instead of reaching a handler, and a file no application claims asks Open with.
    let body = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
    let mounts = String::from_utf8_lossy(&body).into_owned();
    open_snapshot(&target, &opened, ask, &mounts, images)
}

// The run decision and its answer off one snapshot; the mount table is the caller's, so a test can name a noexec volume the box does not hold.
fn open_snapshot(
    target: &Path,
    opened: &crate::runid::Opened,
    ask: bool,
    mounts: &str,
    images: &[String],
) -> Outcome {
    match runfile::decide_opened(opened, target, mounts) {
        runfile::Decision::Ask(kind) => {
            if !ask {
                return Err(PROGRAM);
            }
            let handler = if matches!(kind, runfile::Kind::AppImage) {
                crate::desktopid::handler(target)
            } else {
                None
            };
            println!(
                "{}",
                runfile::ask_line(kind, handler.as_ref(), &opened.id, target)
            );
            return Ok(runfile::ASK_RUN);
        }
        // A script missing its bit opens with its handler the way it always did; the menu's Make executable is the one route to the bit.
        runfile::Decision::MakeExecutable(runfile::Kind::Script) => {}
        // A binary missing its bit is refused for every caller, since an AppImage launcher would run it; its own status names that cause, not a missing application.
        runfile::Decision::MakeExecutable(_) => {
            return Err(Refusal { code: runfile::NOT_EXECUTABLE, ..PROGRAM });
        }
        // A program on a noexec volume answers the run card's own status, so the window names the volume and not a missing application.
        runfile::Decision::RefuseNoExec => {
            return Err(Refusal {
                code: runfile::RUN_NOEXEC,
                message: "that program is on a volume that does not allow running files",
                key: "dialogs.file.run.noexec",
            });
        }
        runfile::Decision::OpenNormally => {}
    }
    open_normally(target, ask, images)
}

// Past every run decision: handed to GIO and waited on, the way the opener always did.
fn open_normally(target: &Path, ask: bool, images: &[String]) -> Outcome {
    // corner: waited for, not detached, and on an archive that wait is a cold handler start; see AGENTS.md "Opening a file".
    let launcher = crate::imageopen::launcher(target, images)
        .or_else(|| empty_by_name(target))
        .unwrap_or_else(|| flea::app_scope::command_with_args("gio", "open", [Path::new("open"), target]));
    let finished = match hand_off(launcher) {
        // Minimal Debian, Ubuntu and Alpine installs ship xdg-open without the gio tool.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            hand_off_xdg(target)
        }
        other => other.map(Some),
    };
    match finished {
        // A still-running xdg-open handed off to the application it started.
        Ok(None) => Ok(0),
        Ok(Some(status)) if status.success() => Ok(0),
        // A launcher that refused, which a spawn nobody waited on used to report as a clean handoff.
        Ok(Some(_)) => {
            // A file no application claims opens the approved Open with dialog instead, on the window's path alone.
            if ask && crate::desktopid::unclaimed(target) {
                println!(r#"{{"ask":"openWith"}}"#);
                return Ok(runfile::ASK_OPEN_WITH);
            }
            Err(Refusal {
                code: FAILED,
                message: "no application on this system opened that file",
                key: "dialogs.file.open.failed",
            })
        }
        Err(_) => Err(Refusal {
            code: FAILED,
            message: "nothing on this system could be asked to open that file",
            key: "dialogs.file.run.spawn_handler",
        }),
    }
}

// The opener runs with Flea's own environment taken back, in its own process group.
fn detached(mut launcher: Command) -> Command {
    prepare(&mut launcher);
    launcher
        // The handler outlives us, so an inherited pipe would kill it on its first write; see AGENTS.md "Opening a file".
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Its own process group, so nothing that later kills Flea's group reaches the opened program.
        .process_group(0);
    launcher
}

// The GIO opener is waited on for its answer.
fn hand_off(launcher: Command) -> std::io::Result<std::process::ExitStatus> {
    detached(launcher).status()
}

// xdg-open generic mode waits for the handler, so poll briefly for a refusal and hand off a live child.
fn hand_off_xdg(target: &Path) -> std::io::Result<Option<std::process::ExitStatus>> {
    hand_off_xdg_in(target, &mut flea::app_scope::Batch::default())
}

fn hand_off_xdg_in(
    target: &Path,
    scope: &mut flea::app_scope::Batch,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    let launcher = scope.command_with_args("xdg-open", "open", [target]);
    let mut child = detached(launcher).spawn()?;
    let deadline = Instant::now() + XDG_HANDOFF_BOUND;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            // The child must outlive the opener; reap it once it finally exits.
            let _ = std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(None);
        }
        std::thread::sleep(XDG_HANDOFF_POLL);
    }
}

// GIO types every empty file application/x-zerosize, which nothing claims, so an empty notes.md opens with its name's type's default.
fn empty_by_name(target: &Path) -> Option<Command> {
    if !std::fs::metadata(target).is_ok_and(|meta| meta.is_file() && meta.len() == 0) {
        return None;
    }
    let name = target.file_name()?.to_str()?;
    let mime = crate::backend::mime::Db::load().lookup(name)?.to_string();
    let app = crate::desktopid::resolve(&crate::desktopid::default_handler_gio(&mime))?;
    Some(flea::app_scope::command_with_args(
        "gio",
        &flea::app_scope::label_from_path(&app),
        [Path::new("launch"), &app, target],
    ))
}

#[cfg(test)]
#[path = "open_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "open_scope_tests.rs"]
pub(crate) mod scope_tests;
