use super::model::Model;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};

const MAX_PENDING_TERMINALS: usize = 4;

type TerminalJob = (&'static str, JoinHandle<io::Result<Child>>);

#[derive(Default)]
pub(super) struct Pending(Vec<TerminalJob>);

impl Pending {
    pub(super) fn running(&self) -> bool {
        !self.0.is_empty()
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        // The terminal is restored before the model drops. Finish accepted launches and reap any already exited child.
        for (_, job) in self.0.drain(..) {
            if let Ok(Ok(mut child)) = job.join() {
                let _ = child.try_wait();
            }
        }
    }
}

pub fn terminal(model: &mut Model, window: bool) -> io::Result<()> {
    let jobs = &mut model.terminal_launches.0;
    if jobs.len() >= MAX_PENDING_TERMINALS {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            super::words::Text::Key("dialogs.file.terminal.busy"),
        ));
    }
    let label = if window {
        "tui.actions.new_flea_window"
    } else {
        "keys.action.openTerminal"
    };
    let path = model.path.clone();
    let job = thread::Builder::new()
        .name("flea-terminal".into())
        .spawn(move || spawn_terminal(&path, window))?;
    jobs.push((label, job));
    Ok(())
}

pub(super) fn poll(model: &mut Model) {
    while let Some(index) = model
        .terminal_launches
        .0
        .iter()
        .position(|(_, job)| job.is_finished())
    {
        let (label, job) = model.terminal_launches.0.swap_remove(index);
        match job.join() {
            Ok(Ok(child)) => model.launched(label, child),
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
        resolve(&path, &payload, XdgExec::Separator).command()
    } else {
        resolve(&path, &[], XdgExec::Separator).command()
    };
    detached(command)
}

pub fn agent(path: &Path) -> io::Result<Child> {
    // One argv for the menu row, the A key and the TUI: ui_logic_custom_actions owns it.
    let argv = flea::ui_logic_custom_actions::agent::argv();
    let mut command = Command::new(&argv[0]);
    command.args(&argv[1..]).current_dir(path);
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
