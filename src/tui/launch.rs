use super::model::Model;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAX_PENDING_LAUNCHES: usize = 4;
const OPEN_QUIT_GRACE: Duration = Duration::from_millis(150);

enum OnQuit {
    Join,
    WaitBriefly,
}

struct LaunchJob {
    label: &'static str,
    on_quit: OnQuit,
    queued_error_generation: Option<u64>,
    worker: JoinHandle<io::Result<Option<Child>>>,
}

#[derive(Default)]
pub(super) struct Pending(Vec<LaunchJob>);

impl Pending {
    pub(super) fn running(&self) -> bool {
        !self.0.is_empty()
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        // Give accepted opens time to hand off before exit, with one deadline for the whole queue.
        let deadline = Instant::now() + OPEN_QUIT_GRACE;
        for LaunchJob { on_quit, worker, .. } in self.0.drain(..) {
            if matches!(on_quit, OnQuit::WaitBriefly) {
                while !worker.is_finished() {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    thread::sleep(remaining.min(Duration::from_millis(5)));
                }
                if !worker.is_finished() {
                    continue;
                }
            }
            if let Ok(Ok(Some(mut child))) = worker.join() {
                let _ = child.try_wait();
            }
        }
    }
}

pub fn terminal(model: &mut Model, window: bool) -> io::Result<()> {
    let label = if window {
        "tui.actions.new_flea_window"
    } else {
        "keys.action.openTerminal"
    };
    let path = model.path.clone();
    enqueue(model, label, "dialogs.file.terminal.busy", OnQuit::Join, None, move || {
        spawn_terminal(&path, window).map(Some)
    })
}

pub(super) fn agent(model: &mut Model) -> io::Result<()> {
    let path = model.path.clone();
    enqueue(model, "tui.actions.agent", "jobs.error.busy", OnQuit::Join, None, move || {
        let path = path.canonicalize()?;
        if !path.is_dir() {
            return Err(super::words::error(
                "tui.actions.an_agent_needs_a_folder_to_open_in",
            ));
        }
        spawn_agent(&path).map(Some)
    })
}

pub(super) fn open(model: &mut Model, path: PathBuf) -> io::Result<()> {
    use flea::bytename::ExactText as _;

    let queued_error_generation = (!model.error.is_empty()).then_some(model.error_generation);
    let launch = move || {
        match crate::open::open(&path.exact_text()) {
            Ok(crate::open::IS_DIRECTORY) => Err(super::words::error("feedback.os.is_a_folder")),
            Ok(_) => Ok(None),
            Err(refusal) if refusal.key == crate::open::PROGRAM_REFUSAL_KEY => {
                let name = path.file_name().unwrap_or(path.as_os_str()).exact_text();
                let reason = super::words::args(
                    refusal.key,
                    vec![flea::bytename::display(&name).into_owned().into()],
                );
                // The reason is the run card's title and does not say that nothing opened.
                Err(io::Error::other(super::words::Text::Joined(vec![
                    super::words::Text::Key("tui.model.could_not_open_selected_file"),
                    ": ".into(),
                    reason,
                ])))
            }
            Err(refusal) => Err(super::words::error(refusal.key)),
        }
    };
    enqueue(
        model,
        "keys.action.open",
        "dialogs.file.open.busy",
        OnQuit::WaitBriefly,
        queued_error_generation,
        launch,
    )
}

pub(super) fn printer_setup(model: &mut Model, argv: Vec<String>) -> io::Result<()> {
    enqueue(model, "dialogs.output.setup", "jobs.error.busy", OnQuit::Join, None, move || {
        let Some((program, arguments)) = argv.split_first() else {
            return Ok(None);
        };
        let label = flea::app_scope::label_from_path(Path::new(program));
        let command = flea::app_scope::command_with_args(program, &label, arguments);
        detached(command).map(Some).map_err(|error| {
            io::Error::other(super::words::args(
                "dialogs.output.error.operation",
                vec![crate::error::io_message(&error).into()],
            ))
        })
    })
}

fn enqueue(
    model: &mut Model,
    label: &'static str,
    busy: &'static str,
    on_quit: OnQuit,
    queued_error_generation: Option<u64>,
    launch: impl FnOnce() -> io::Result<Option<Child>> + Send + 'static,
) -> io::Result<()> {
    let jobs = &mut model.pending_launches.0;
    if jobs.len() >= MAX_PENDING_LAUNCHES {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            super::words::Text::Key(busy),
        ));
    }
    let worker = thread::Builder::new()
        .name("flea-launch".into())
        .spawn(launch)?;
    jobs.push(LaunchJob { label, on_quit, queued_error_generation, worker });
    Ok(())
}

pub(super) fn poll(model: &mut Model) {
    while let Some(index) = model
        .pending_launches
        .0
        .iter()
        .position(|job| job.worker.is_finished())
    {
        let LaunchJob { label, queued_error_generation, worker, .. } =
            model.pending_launches.0.swap_remove(index);
        match worker.join() {
            Ok(Ok(Some(child))) => model.launched(label, child),
            Ok(Ok(None)) => {
                if queued_error_generation == Some(model.error_generation) {
                    model.dismiss_error();
                }
            }
            Ok(Err(error)) => model.fail_io(&error),
            Err(_) => model.fail_text(super::words::args(
                "tui.launch.could_not_finish",
                vec![
                    super::words::Text::Key(label),
                    "the launch worker panicked".into(),
                ],
            )),
        }
    }
}

fn spawn_terminal(path: &Path, window: bool) -> io::Result<Child> {
    use flea::terminal_launch::{resolve, XdgExec};

    let path = path.canonicalize()?;
    if !path.is_dir() {
        return Err(super::words::error(
            "tui.launch.that_is_not_a_folder_so_no_terminal_was_opened",
        ));
    }
    let command = if window {
        let payload = [
            std::env::current_exe()?.into_os_string(),
            "--tui".into(),
            path.as_os_str().to_owned(),
        ];
        resolve(&path, &payload, XdgExec::Separator).scoped_command("terminal")
    } else {
        resolve(&path, &[], XdgExec::Separator).scoped_command("terminal")
    };
    detached(command)
}

fn spawn_agent(path: &Path) -> io::Result<Child> {
    // One argv for the menu row, the A key and the TUI: ui_logic_custom_actions owns it.
    let argv = flea::ui_logic_custom_actions::agent::argv();
    let program = &argv[0];
    let label = flea::app_scope::label_from_path(Path::new(program));
    let mut command = flea::app_scope::command_with_args(program, &label, &argv[1..]);
    command.current_dir(path);
    detached(command)
}

fn detached(mut command: Command) -> io::Result<Child> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|error| missing(error, &command))
}

// A program that is not there is named in a sentence, never left as the bare not-found cause.
pub(super) fn missing(error: io::Error, command: &Command) -> io::Error {
    if error.kind() != io::ErrorKind::NotFound {
        return error;
    }
    let program = command.get_program().to_string_lossy().into_owned();
    io::Error::other(super::words::args(
        "tui.launch.program_not_found",
        vec![program.into()],
    ))
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
