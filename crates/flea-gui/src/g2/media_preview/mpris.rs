//! One player's MPRIS bridge: the flea-mpris helper, started on the first play and ended with the player.
use flea::ui_logic_media_preview::session::Remote;
use std::ffi::OsStr;
#[cfg(not(test))]
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;

/// Override for the shipped helper.
#[cfg(not(test))]
pub const HELPER_ENV: &str = "FLEA_MPRIS";

#[cfg(not(test))]
pub fn program(value: Option<OsString>) -> PathBuf {
    program_for(std::env::current_exe().ok().as_deref(), value.as_deref())
}

fn program_for(exe: Option<&Path>, manual: Option<&OsStr>) -> PathBuf {
    flea::install_paths::helper_program_for(exe, manual, "flea-mpris")
}

/// The UI's end: state lines go out, remote commands come back; dropping it kills the helper.
pub struct Mpris {
    lines: mpsc::Sender<String>,
    #[cfg(test)]
    pub(super) worker: Option<std::thread::JoinHandle<()>>,
}

impl Mpris {
    /// Starts the helper off the UI thread; `first` is the state line it is given once it is up.
    pub fn start(program: PathBuf, first: String, remote: async_channel::Sender<Remote>) -> Self {
        let (lines, received) = mpsc::channel::<String>();
        let _ = lines.send(first);
        let worker = std::thread::Builder::new()
            .name("flea-mpris".into())
            .spawn(move || run(program, &received, remote));
        #[cfg(not(test))]
        drop(worker);
        Self {
            lines,
            #[cfg(test)]
            worker: worker.ok(),
        }
    }

    pub fn send(&self, line: String) {
        let _ = self.lines.send(line);
    }
}

fn run(program: PathBuf, lines: &mpsc::Receiver<String>, remote: async_channel::Sender<Remote>) {
    let spawned = Command::new(&program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            eprintln!("flea-gui: {}: {error}", program.display());
            return;
        }
    };
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return;
    };
    let reader = std::thread::Builder::new()
        .name("flea-mpris-read".into())
        .spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(command) = Remote::parse(line.trim_end())
                    && remote.send_blocking(command).is_err()
                {
                    break;
                }
            }
        });
    for line in lines {
        if writeln!(stdin, "{line}").is_err() {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    if let Ok(reader) = reader {
        let _ = reader.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn mpris_override_then_bundled_helper_then_packaged_fallback() -> std::io::Result<()> {
        let root = crate::g2::media_preview::TestRoot::new();
        let exe = root.0.join("bin/flea-gui");
        let bundled = root.0.join("lib/flea/flea-mpris");
        std::fs::create_dir(root.0.join("bin"))?;
        std::fs::write(&exe, "")?;
        std::fs::create_dir_all(root.0.join("lib/flea"))?;
        std::fs::write(&bundled, "#!/bin/sh\nexit 0\n")?;
        std::fs::set_permissions(&bundled, std::fs::Permissions::from_mode(0o700))?;

        let resolve = |value| program_for(Some(&exe), value);
        let manual = OsStr::new("/fixture/mpris");
        assert_eq!(resolve(Some(manual)), Path::new(manual));
        assert_eq!(resolve(Some(OsStr::new(""))), bundled);
        assert_eq!(resolve(None), bundled);
        std::fs::remove_file(&bundled)?;
        assert_eq!(
            resolve(None),
            flea::install_paths::helper_program_for(None, None, "flea-mpris")
        );
        Ok(())
    }
}
