use super::{backup, channel, machine, transport, workdir, Channel, Install, Kind, State};
use machine::Event;
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const PRESENTER: &str = "omarchy-launch-floating-terminal-with-presentation";
const PACMAN: &str = "/usr/bin/pacman";

pub(super) fn install(
    installed: &Install,
    track: Channel,
    mut observe: impl FnMut(&machine::State),
) -> Result<(), String> {
    let mut state = machine::State::Idle;
    let mut emit = |event| {
        state = state
            .transition(event)
            .map_err(|_| "the updater received an event out of order")?;
        observe(&state);
        Ok(())
    };
    emit(Event::Check)?;
    let result = execute(installed, track, &mut emit);
    match &result {
        Ok(event) => emit(match event {
            Outcome::Current => Event::NoUpdate,
            Outcome::HandedOff => Event::HandedOff,
            Outcome::Installed => Event::Installed,
        }),
        Err(message) => emit(Event::Fail {
            message: message.clone(),
            can_retry: true,
        }),
    }?;
    result.map(|_| ())
}

enum Outcome {
    Current,
    HandedOff,
    Installed,
}

fn execute(
    installed: &Install,
    track: Channel,
    emit: &mut impl FnMut(Event) -> Result<(), &'static str>,
) -> Result<Outcome, String> {
    if installed.kind == Kind::Opr && track == Channel::Stable && track == installed.build_channel()
    {
        emit(Event::Delegate)?;
        let mut presenter = Command::new(PRESENTER);
        crate::terminal::detach(&mut presenter);
        presenter
            .arg("omarchy-update")
            .spawn()
            .map_err(|_| "Omarchy's updater could not be started, so nothing was updated")?;
        return Ok(Outcome::HandedOff);
    }
    let check = installed.check(track);
    let switch = check.state == State::Switch;
    match check.state {
        State::Current | State::Unchecked => return Ok(Outcome::Current),
        State::Failed(why) => return Err(why.into()),
        State::Available | State::Switch => {}
    }
    emit(Event::Offer {
        version: check.latest.ok_or("the update has no release version")?,
        notes: check
            .release
            .as_ref()
            .map(|release| release.notes.clone())
            .unwrap_or_default(),
        switch,
    })?;
    if let Some(release) = check.release {
        emit(Event::Download)?;
        let cache = workdir::cache().map_err(|error| error.to_string())?;
        let mut work = workdir::WorkDir::new(&cache).map_err(|error| error.to_string())?;
        let path = work.path().join(&release.asset.name);
        transport::download(&release.asset, &path, |percent| {
            emit(Event::Progress(percent))
        })?;
        let asset = transport::verify(&path, &release.asset.sha256)?;
        emit(Event::Progress(100))?;
        emit(Event::Verified {
            path: path.clone(),
            sha256: release.asset.sha256.clone(),
        })?;
        ensure_channel(track)?;
        if switch && track == Channel::Stable {
            backup_state(Some(release.min_state_version))?;
        }
        emit(Event::Install)?;
        if let Some(standalone) = &installed.standalone {
            standalone
                .apply(asset, &release.version, &release.asset.sha256)
                .map_err(|error| error.to_string())?;
            return Ok(Outcome::Installed);
        }
        let outcome = pacman(Some(&path), switch)?;
        if matches!(outcome, Outcome::HandedOff) {
            work.keep();
        }
        Ok(outcome)
    } else {
        ensure_channel(track)?;
        backup_state(None)?;
        emit(Event::Install)?;
        pacman(None, true)
    }
}

fn ensure_channel(track: Channel) -> Result<(), String> {
    if channel::read().channel != track {
        return Err("the selected update channel changed while preparing the update".into());
    }
    Ok(())
}

fn backup_state(target: Option<u32>) -> Result<(), String> {
    if let Some(path) = backup::save(target)? {
        eprintln!("flea: backed up settings to {}", path.display());
    }
    Ok(())
}

fn pacman_args(package: Option<&Path>, switch: bool) -> Vec<OsString> {
    let operation = if package.is_some() { "-U" } else { "-S" };
    let mut args = vec![PACMAN.into(), operation.into(), "--noconfirm".into()];
    if switch {
        // Pacman defaults to keeping a conflicting package. Ask flag 4 selects the explicit switch.
        args.extend(["--ask".into(), "4".into()]);
    }
    args.push(package.map_or_else(|| "flea".into(), |path| path.as_os_str().to_owned()));
    args
}

fn pacman(package: Option<&Path>, switch: bool) -> Result<Outcome, String> {
    let args = pacman_args(package, switch);
    let result = crate::backend::locale::command("pkexec")
        .arg("--disable-internal-agent")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output();
    match result {
        Ok(output) if output.status.success() => Ok(Outcome::Installed),
        Ok(output) if polkit_unavailable(&output) => floating_terminal(&args),
        Err(error) if error.kind() == io::ErrorKind::NotFound => floating_terminal(&args),
        _ => Err("pacman could not install the update or authorization was declined".into()),
    }
}

fn polkit_unavailable(output: &Output) -> bool {
    output.status.code() == Some(127)
        && (output.stderr.starts_with(b"Error getting authority: ")
            || output.stderr
                == b"Error executing command as another user: No authentication agent found.\n")
}

fn floating_terminal(args: &[OsString]) -> Result<Outcome, String> {
    // Omarchy's app ID floats this terminal. Passing argv directly avoids its presentation wrapper's shell.
    let mut child = Command::new("xdg-terminal-exec");
    crate::terminal::detach(&mut child);
    child
        .args([
            "--app-id=org.omarchy.terminal",
            "--title=Flea",
            "-e",
            "sudo",
            "--",
        ])
        .args(args)
        .spawn()
        .map_err(|_| "could not open Omarchy's terminal for the package update")?;
    Ok(Outcome::HandedOff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn update_pacman_arguments_keep_paths_as_one_literal_argument() {
        let path = Path::new("/home/test/cache dir/flea; value.pkg.tar.zst");
        assert_eq!(
            pacman_args(Some(path), false),
            [PACMAN, "-U", "--noconfirm", path.to_str().unwrap()]
        );
        assert_eq!(
            pacman_args(None, true),
            [PACMAN, "-S", "--noconfirm", "--ask", "4", "flea"]
        );
    }

    #[test]
    fn update_polkit_fallback_refuses_to_retry_a_denied_transaction() {
        let result = |code, stderr: &[u8]| Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: Vec::new(),
            stderr: stderr.to_vec(),
        };
        assert!(polkit_unavailable(&result(
            127,
            b"Error getting authority: unavailable\n"
        )));
        assert!(polkit_unavailable(&result(
            127,
            b"Error executing command as another user: No authentication agent found.\n"
        )));
        assert!(!polkit_unavailable(&result(127, b"Not authorized\n")));
        assert!(!polkit_unavailable(&result(126, b"Request dismissed\n")));
    }
}
