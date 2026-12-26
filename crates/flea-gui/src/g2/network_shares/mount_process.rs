//! GIO command construction keeps credentials on stdin and fixes the process locale.
use super::mount::{Effect, Mounts, Phase};
use crate::g2::device_rail::{process::Job, secret::Secret};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

fn auth_program_for(exe: Option<&Path>, manual: &OsStr) -> PathBuf {
    flea::install_paths::helper_program_for(exe, Some(manual), "flea-gio-auth")
}

// The helper's own hard limit in seconds, above the thirty its prompts wait; the flight's deadline is the same.
const HELPER_LIMIT: u64 = 35;

fn auth_job(program: PathBuf, uri: String, remember: bool) -> Job {
    let mut job = tailnet_job(program, &[], uri);
    if remember {
        job.native_args.insert(1, "--store-password".into());
    }
    job
}

// The helper answers ssh's first-time host key question for these identities alone, see tools/flea-gio-auth.
fn tailnet_job(program: PathBuf, identities: &[String], uri: String) -> Job {
    let mut job = Job::c_locale(vec![
        "timeout".into(),
        "--".into(),
        HELPER_LIMIT.to_string(),
    ]);
    job.native_args = vec![program.into_os_string()];
    for identity in identities {
        job.native_args.push("--tailnet-identity".into());
        job.native_args.push(identity.into());
    }
    job.native_args.push(uri.into());
    job
}

impl Mounts {
    pub(super) fn run(&mut self, phase: Phase, now: u64) -> Vec<Effect> {
        if phase == Phase::Info {
            self.keep_flight();
        }
        let Some(f) = &mut self.flight else {
            return Vec::new();
        };
        f.phase = phase;
        let helper = phase == Phase::Auth || (phase == Phase::Mount && !f.identities.is_empty());
        f.due = now + if helper { HELPER_LIMIT * 1000 } else { 15_000 };
        let uri = f.request.uri.clone();
        let mut job = match phase {
            Phase::Mount if flea::ui_logic_network_shares::protocols::scheme_of(&uri) == "smb" => {
                Job::c_locale(vec![
                    "gio".into(),
                    "mount".into(),
                    "--anonymous".into(),
                    "--".into(),
                    uri,
                ])
            }
            Phase::Mount if !f.identities.is_empty() => tailnet_job(
                auth_program_for(std::env::current_exe().ok().as_deref(), &self.auth_binary),
                &f.identities,
                uri,
            ),
            Phase::Mount | Phase::Keyring => {
                Job::c_locale(vec!["gio".into(), "mount".into(), "--".into(), uri])
            }
            Phase::Auth => auth_job(
                auth_program_for(std::env::current_exe().ok().as_deref(), &self.auth_binary),
                uri,
                f.request.remember && super::keyring::smb(&f.request.uri),
            ),
            Phase::Info => Job::c_locale(vec!["gio".into(), "info".into(), "--".into(), uri]),
            Phase::Shares => Job::c_locale(vec!["gio".into(), "list".into(), "--".into(), uri]),
            _ => return Vec::new(),
        };
        if phase == Phase::Auth {
            let mut input = Secret::from_bytes(f.request.password.expose());
            input.push_str("\n");
            job.stdin = Some(input);
        }
        vec![Effect::Run {
            generation: self.generation,
            phase,
            job,
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::g2::device_rail::bfx_net_tests::capture;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn auth_override_then_bundled_non_utf8_path_then_packaged_fallback() -> std::io::Result<()> {
        let root = crate::g2::media_preview::TestRoot::new();
        let prefix = root.0.join(OsStr::from_bytes(b"prefix-\xff"));
        let exe = prefix.join("bin/flea-gui");
        let bundled = prefix.join("lib/flea/flea-gio-auth");
        std::fs::create_dir_all(prefix.join("bin"))?;
        std::fs::write(&exe, "")?;
        std::fs::create_dir_all(prefix.join("lib/flea"))?;
        flea::executable_file::write(&bundled, b"#!/bin/sh\nprintf '%s' \"$1\"\n", 0o700)?;

        let resolve = |value| auth_program_for(Some(&exe), OsStr::new(value));
        assert_eq!(resolve("/fixture/auth"), Path::new("/fixture/auth"));
        let helper = resolve("");
        assert_eq!(helper, bundled);
        let job = auth_job(helper, "smb://host/".into(), false);
        assert_eq!(job.command_line().nth(3), Some(bundled.as_os_str()));
        let outcome = capture(job);
        assert_eq!(outcome.code, 0);
        assert_eq!(outcome.stdout, "smb://host/");
        std::fs::remove_file(&bundled)?;
        assert_eq!(
            resolve(""),
            flea::install_paths::helper_program_for(None, None, "flea-gio-auth")
        );
        Ok(())
    }
}
