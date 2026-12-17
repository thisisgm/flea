use super::{address_space_limit, Process, Stop};
use crate::backend::testdir::TestDir;
use crate::plugin_runtime::tests::{config, ECHO};
use std::{io, os::unix::process::CommandExt, process::Command};

#[test]
fn address_space_respects_inherited_hard_limit() {
    for (inherited, expected) in [
        (libc::RLIM_INFINITY, 4 << 30),
        (8 << 30, 4 << 30),
        (1 << 30, 1 << 30),
        (512 << 20, 512 << 20),
    ] {
        assert_eq!(address_space_limit(inherited), expected);
    }
}

#[test]
fn plugin_starts_under_a_one_gib_hard_limit() {
    const CHILD: &str = "FLEA_TEST_PLUGIN_LIMIT_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let dir = TestDir::new("plugin-as-limit");
        let config = config(&dir, ECHO);
        Process::start(&config, &Stop::new()).expect("plugin completes its ready handshake");
        return;
    }

    let test = concat!(module_path!(), "::plugin_starts_under_a_one_gib_hard_limit");
    let test = test.split_once("::").unwrap().1;
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", test])
        .env(CHILD, "1")
        .env("LC_ALL", "C");
    // Lower the limit only in the subprocess so parallel tests keep their limits.
    // SAFETY: The closure runs in the forked test child before exec and calls only async-signal-safe `setrlimit`.
    unsafe {
        command.pre_exec(|| {
            let limits = libc::rlimit {
                rlim_cur: 1 << 30,
                rlim_max: 1 << 30,
            };
            // SAFETY: `limits` is a valid initialized `libc::rlimit` struct.
            if libc::setrlimit(libc::RLIMIT_AS, &limits) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let output = command.output().expect("start the limited test process");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "limited test process failed: {stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
