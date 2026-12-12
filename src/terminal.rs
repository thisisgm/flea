use flea::terminal_launch::{self, XdgExec};
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

// The exit status ui/Opener.qml reads. 0 is a successful handoff and needs no name.
pub const FAILED: i32 = 2;

// Canonical, so a relative path and a symlink both name the one real directory the terminal sits in.
fn resolved(path: &str) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

// xdg-terminal-exec is the OEM route: `omarchy default terminal` configures what it reads,
// and --dir= names the working directory without taking a command.
pub fn open_terminal(path: &str) -> i32 {
    let target = match resolved(path) {
        Some(p) if p.is_dir() => Some(p),
        // A file row, a dangling link included, opens in the folder that lists it, not its link target's.
        _ if Path::new(path).symlink_metadata().is_ok() => listing_folder(path),
        _ => None,
    };
    let Some(target) = target.filter(|p| p.is_dir()) else {
        // The reason is elided, never shown raw, and the path is the user's own input.
        eprintln!(
            "flea: that folder could not be opened in a terminal; check that it still exists"
        );
        return FAILED;
    };
    let terminal = terminal_launch::resolve(&target, &[], XdgExec::Separator).command();
    match spawn(terminal) {
        Ok(()) => 0,
        Err(_) => {
            eprintln!("flea: nothing on this system could be asked to open a terminal there");
            FAILED
        }
    }
}

// A bare file name is listed in the folder flea was started in.
fn listing_folder(path: &str) -> Option<PathBuf> {
    match Path::new(path).parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.canonicalize().ok(),
        _ => resolved("."),
    }
}

pub(crate) fn open_argv(
    batch: &mut terminal_launch::CommandBatch,
    directory: &Path,
    argv: &[String],
) -> std::io::Result<()> {
    if argv.is_empty() {
        return Err(std::io::Error::other("empty terminal action"));
    }
    let target = directory.canonicalize()?;
    let payload: Vec<_> = flea::bytename::args(argv)
        .map(std::borrow::Cow::into_owned)
        .collect();
    spawn(batch.resolve(&target, &payload).command())
}

struct PendingTerminals {
    started: bool,
    children: Vec<Child>,
}

static PENDING: Mutex<PendingTerminals> = Mutex::new(PendingTerminals {
    started: false,
    children: Vec::new(),
});
static NEW_TERMINAL: Condvar = Condvar::new();

fn spawn(mut terminal: Command) -> io::Result<()> {
    detach(&mut terminal);
    {
        // Start the reaper first so a failed thread start cannot leave an unowned child.
        let mut pending = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
        if !pending.started {
            std::thread::Builder::new()
                .name("flea-terminal-reaper".into())
                .spawn(reap_terminals)?;
            pending.started = true;
        }
    }
    let child = terminal.spawn()?;
    PENDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .children
        .push(child);
    NEW_TERMINAL.notify_one();
    Ok(())
}

fn reap_terminals() {
    let mut children = Vec::new();
    loop {
        {
            let pending = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
            let mut pending = NEW_TERMINAL
                .wait_while(pending, |pending| {
                    children.is_empty() && pending.children.is_empty()
                })
                .unwrap_or_else(PoisonError::into_inner);
            children.append(&mut pending.children);
        }
        children.retain_mut(|child| match child.try_wait() {
            Ok(status) => status.is_none(),
            Err(error) => error.kind() == io::ErrorKind::Interrupted,
        });
        // Use a bounded wait only while a terminal is still running.
        if !children.is_empty() {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

// The guards every program Flea starts and does not wait for carries; src/update.rs hands its updater the same.
pub fn detach(child: &mut Command) {
    // One helper owns the environment, so a new guard reaches every launcher at once; see src/open.rs.
    crate::open::prepare(child);
    // The child outlives us, so an inherited pipe would kill it on its first write; see AGENTS.md "Opening a file".
    child.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Its own process group, so nothing that later kills Flea's group reaches the child.
    child.process_group(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn a_detached_child_loses_every_tear_off_variable() {
        let mut child = Command::new(std::env::current_exe().unwrap());
        for name in crate::tearoff::ENV {
            child.env(name, "stale");
        }
        detach(&mut child);
        for name in crate::tearoff::ENV {
            let entry = child.get_envs().find(|(key, _)| *key == OsStr::new(name));
            assert_eq!(entry, Some((OsStr::new(name), None)), "{name} survived detach");
        }
    }
}
