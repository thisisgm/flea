use super::{backup, channel, machine, transport, workdir, Channel, Install, Kind, State};
use flea::terminal_launch::{self, XdgExec};
use machine::Event;
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const PRESENTER: &str = "omarchy-launch-floating-terminal-with-presentation";
const PACMAN: &str = "/usr/bin/pacman";
const CONFLICT_SWITCH: &str = "4";
const POLKIT_UNAVAILABLE: i32 = 127;
const MAX_DIAGNOSTIC_CHARS: usize = 240;
const INSTALL_IN_TERMINAL: &str = r#"
    dir=$1 package=$2 marker=$3
    shift 3
    fail() {
        printf 'flea: %s\n' "$1" >&2
        if [ -t 0 ]; then
            printf '%s' 'Press Enter to close this window. ' >&2
            IFS= read -r _
        fi
        exit 1
    }
    cleanup() {
        /usr/bin/rm -f -- "$package" &&
            /usr/bin/rm -f -- "$marker" &&
            /usr/bin/rmdir -- "$dir"
    }
    {
        /usr/bin/flock -s 9 || fail 'could not lock the package update directory'
        [ -f "$package" ] || fail 'the downloaded package is missing. Run the update again'
        [ -f "$marker" ] && [ ! -L "$marker" ] || fail 'the package update marker is missing or invalid'
        trap cleanup EXIT
        trap 'exit 129' HUP
        trap 'exit 130' INT
        trap 'exit 143' TERM
        printf 'ready\n' >> "$marker" || fail 'could not signal package update readiness'
        sudo -- "$@"
        exit "$?"
    } 9<"$dir" || fail 'could not open the package update directory'
"#;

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
        ensure_channel(track)?;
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
            .and_then(|release| release.notes.clone())
            .unwrap_or_default(),
        switch,
    })?;
    if let Some(release) = check.release {
        emit(Event::Download)?;
        let cache = workdir::cache().map_err(|error| error.to_string())?;
        let mut work = workdir::WorkDir::download(&cache).map_err(|error| error.to_string())?;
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
                .apply(asset, &release.version, &release.asset.sha256, || {
                    ensure_channel(track)
                })
                .map_err(|error| error.to_string())?;
            return Ok(Outcome::Installed);
        }
        pacman(Some((&path, &mut work)), switch)
    } else {
        ensure_channel(track)?;
        backup_state(None)?;
        emit(Event::Install)?;
        pacman(None, true)
    }
}

fn ensure_channel(track: Channel) -> Result<(), String> {
    channel::ensure(track, channel::read()?)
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
        args.extend(["--ask".into(), CONFLICT_SWITCH.into()]);
    }
    args.push(package.map_or_else(|| "flea".into(), |path| path.as_os_str().to_owned()));
    args
}

fn pacman(
    package: Option<(&Path, &mut workdir::WorkDir)>,
    switch: bool,
) -> Result<Outcome, String> {
    let args = pacman_args(package.as_ref().map(|(path, _)| *path), switch);
    install_package(crate::backend::locale::command("pkexec"), &args, |args| {
        floating_terminal(args, package)
    })
}

fn install_package(
    mut helper: Command,
    args: &[OsString],
    fallback: impl FnOnce(&[OsString]) -> Result<Outcome, String>,
) -> Result<Outcome, String> {
    let target = args
        .last()
        .ok_or("pacman arguments are missing the package")?
        .to_string_lossy();
    let result = helper
        .arg("--disable-internal-agent")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output();
    let retry =
        || fallback(args).map_err(|error| format!("pacman could not install {target}: {error}"));
    match result {
        Ok(output) if output.status.success() => Ok(Outcome::Installed),
        Ok(output) if polkit_unavailable(&output) => retry(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => retry(),
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let diagnostic: String = stderr
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or_default()
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_DIAGNOSTIC_CHARS)
                .collect();
            let message = format!(
                "pkexec/pacman could not install {target} ({})",
                output.status
            );
            if diagnostic.is_empty() {
                Err(message)
            } else {
                Err(format!("{message}: {diagnostic}"))
            }
        }
        Err(error) => Err(format!("could not start pkexec for {target}: {error}")),
    }
}

fn polkit_unavailable(output: &Output) -> bool {
    output.status.code() == Some(POLKIT_UNAVAILABLE)
        && (output.stderr.starts_with(b"Error getting authority: ")
            || output.stderr
                == b"Error executing command as another user: No authentication agent found.\n")
}

fn floating_terminal(
    args: &[OsString],
    package: Option<(&Path, &mut workdir::WorkDir)>,
) -> Result<Outcome, String> {
    let mut payload: Vec<OsString> = if let Some((path, work)) = &package {
        vec![
            "/bin/sh".into(),
            "-c".into(),
            INSTALL_IN_TERMINAL.into(),
            "flea-update".into(),
            work.path().as_os_str().to_owned(),
            path.as_os_str().to_owned(),
            work.marker().as_os_str().to_owned(),
        ]
    } else {
        vec!["sudo".into(), "--".into()]
    };
    payload.extend_from_slice(args);
    let launch = || {
        use std::ffi::OsStr;

        let directory = std::env::current_dir().unwrap_or_else(|_| "/".into());
        let omarchy = flea::runtime_program::find(OsStr::new("omarchy-menu")).is_some();
        let xdg = omarchy
            .then(|| flea::runtime_program::find(OsStr::new("xdg-terminal-exec")))
            .flatten();
        let child = if let Some(xdg) = xdg {
            let mut child = Command::new(xdg);
            child.args(["--app-id=org.omarchy.terminal", "--title=Flea", "-e"]);
            child.args(&payload);
            child
        } else {
            terminal_launch::resolve(&directory, &payload, XdgExec::Separator).command()
        };
        spawn_update_terminal(child)
    };
    if let Some((_, work)) = package {
        work.hand_off(launch)?;
    } else {
        launch()?;
    }
    Ok(Outcome::HandedOff)
}

fn spawn_update_terminal(mut child: Command) -> Result<(), String> {
    crate::terminal::detach(&mut child);
    child
        .spawn()
        .map(|_| ())
        .map_err(|_| "could not open the terminal for the package update".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn missing_update_terminal_has_a_distro_neutral_error() {
        let root = TestDir::new("missing-update-terminal");
        assert_eq!(
            spawn_update_terminal(Command::new(root.join("terminal"))).unwrap_err(),
            "could not open the terminal for the package update",
        );
    }

    #[test]
    fn update_terminal_reports_missing_package_before_exiting() {
        let root = TestDir::new("update-terminal-guard");
        let work = workdir::WorkDir::new(root.path()).unwrap();
        let output = Command::new("sh")
            .args(["-c", INSTALL_IN_TERMINAL, "flea-update"])
            .arg(work.path())
            .arg(work.path().join("missing.pkg.tar.zst"))
            .arg(work.marker())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stderr).contains("downloaded package is missing"));
    }

    #[test]
    fn update_pacman_arguments_keep_paths_as_one_literal_argument() {
        let path = Path::new("/var/tmp/cache dir/flea; value.pkg.tar.zst");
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
        let root = TestDir::new("update-polkit");
        let package = root.join("flea nightly.pkg.tar.zst");
        let args = pacman_args(Some(&package), true);
        let calls = root.join("fallback");
        for (code, stderr, retry) in [
            (127, "Error getting authority: unavailable", true),
            (
                127,
                "Error executing command as another user: No authentication agent found.",
                true,
            ),
            (127, "Not authorized", false),
            (126, "Request dismissed", false),
            (
                1,
                "error: failed to init transaction (unable to lock database)",
                false,
            ),
        ] {
            let mut helper = Command::new("sh");
            helper.args([
                "-c",
                "printf '%s\\n' \"$1\" >&2; exit \"$2\"",
                "pkexec",
                stderr,
                &code.to_string(),
            ]);
            let outcome = install_package(helper, &args, |retry_args| {
                assert_eq!(retry_args, args);
                std::fs::write(&calls, "terminal").unwrap();
                Ok(Outcome::HandedOff)
            });
            if retry {
                assert!(matches!(outcome, Ok(Outcome::HandedOff)));
                assert_eq!(std::fs::read_to_string(&calls).unwrap(), "terminal");
                std::fs::remove_file(&calls).unwrap();
            } else {
                let reason = outcome.err().unwrap();
                assert!(reason.contains(stderr), "{reason}");
                assert!(reason.contains(&format!("exit status: {code}")), "{reason}");
                assert!(reason.contains(package.to_str().unwrap()), "{reason}");
                assert!(!calls.exists());
            }
        }
    }
}
