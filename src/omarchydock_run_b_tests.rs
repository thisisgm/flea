use super::*;
use std::os::unix::process::CommandExt;

#[path = "omarchydock_run_c_tests.rs"]
mod c_tests;

const PATH_SCAN_CHILD: &str =
    "defaults::omarchydock::run_tests::b_tests::isolated_bare_path_scan_cases";
const SPOOF_127_CHILD: &str =
    "defaults::omarchydock::run_tests::b_tests::isolated_spoofed_127_cases";
const NOFILE_10_CHILD: &str =
    "defaults::omarchydock::run_tests::b_tests::isolated_low_nofile_cases";

const LATER_EXEC_DOCK_SCRIPT: &str = "#!/bin/sh\nprintf 'later-exec:%s\\n' \"$*\"\n";
const NONEXEC_DOCK_BODY: &str = "#!/bin/sh\nprintf 'should-not-run\\n'\n";
const SPOOF_STDERR_127_SCRIPT: &str = "#!/bin/sh\nprintf 'flea:dock-not-found\\n' >&2\nexit 127\n";
const SPOOF_STDOUT_127_SCRIPT: &str = "#!/bin/sh\nprintf 'flea:dock-not-found\\n'\nexit 127\n";
const SPOOF_BOTH_127_SCRIPT: &str =
    "#!/bin/sh\nprintf 'flea:dock-not-found\\n'\nprintf 'flea:dock-not-found\\n' >&2\nexit 127\n";
const ENV_DUMP_DOCK_SCRIPT: &str =
    "#!/bin/sh\nenv\nfor a in \"$@\"; do printf 'ARG=%s\\n' \"$a\"; done\n";

fn test_shells() -> Vec<&'static Path> {
    let mut shells = vec![Path::new(DOCK_SH)];
    for path in ["/bin/dash", "/bin/bash"] {
        let candidate = Path::new(path);
        if candidate.is_file() {
            shells.push(candidate);
        }
    }
    shells
}

fn apply_nofile_limit(cmd: &mut Command, limit: libc::rlim_t) {
    // SAFETY: Runs in the forked child before exec and calls only async-signal-safe getrlimit/setrlimit.
    unsafe {
        cmd.pre_exec(move || {
            let mut r = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) != 0 {
                return Err(io::Error::last_os_error());
            }
            r.rlim_cur = r.rlim_cur.min(limit);
            r.rlim_max = r.rlim_max.min(limit);
            if libc::setrlimit(libc::RLIMIT_NOFILE, &r) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

fn run_before_in_with_env_and_nofile(
    program: &Path,
    shell: &Path,
    dirs: (Option<&Path>, &Path),
    args: (&str, &[&str]),
    path_env: &OsStr,
    nofile: Option<libc::rlim_t>,
    stderr_rem: &mut usize,
) -> Result<Option<Vec<u8>>, String> {
    let (verb, pins) = args;
    let deadline = Instant::now() + Duration::from_secs(5);
    run_spawned_before(verb, deadline, stderr_rem, || {
        let (mut cmd, miss_token) =
            build_dock_command(program, shell, false, dirs.0, dirs.1, verb, pins);
        cmd.env("PATH", path_env);
        if let Some(limit) = nofile {
            apply_nofile_limit(&mut cmd, limit);
        }
        spawn_dock_command(program, verb, pins, cmd, miss_token)
    })
}

#[test]
fn miss_token_is_fresh_per_wrapped_call_absent_when_explicit_and_hidden_from_helper() {
    let dir = TestDir::new("omarchy-run-token");
    let sys_dir = dir.dir("usr/share/omarchy");
    let dock = dir.script("env-dock", ENV_DUMP_DOCK_SCRIPT);
    let sh = Path::new(DOCK_SH);

    let (_, explicit_tok) = build_dock_command(&dock, sh, true, None, &sys_dir, "pinned", &[]);
    assert!(explicit_tok.is_none());

    let (_, tok_a) = build_dock_command(&dock, sh, false, None, &sys_dir, "pinned", &[]);
    let (_, tok_b) = build_dock_command(&dock, sh, false, None, &sys_dir, "pinned", &[]);
    let a = tok_a.expect("wrapped call must allocate miss token");
    let b = tok_b.expect("wrapped call must allocate miss token");
    assert!(
        a.starts_with("flea-dock-miss-") && a.ends_with('\n'),
        "{a:?}"
    );
    assert!(
        b.starts_with("flea-dock-miss-") && b.ends_with('\n'),
        "{b:?}"
    );
    assert_ne!(a, b);

    let mut rem = DOCK_STDERR_FORWARD_MAX;
    let dl = Instant::now() + Duration::from_secs(5);
    let out = run_before_in(
        &dock,
        sh,
        false,
        (None, &sys_dir),
        ("pinned", &["folio"]),
        dl,
        &mut rem,
    )
    .unwrap()
    .expect("env dock should succeed");
    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains("flea-dock-miss-"), "token leaked: {text}");
    assert!(text.contains("ARG=pinned\nARG=folio\n"), "{text}");
    assert_eq!(rem, DOCK_STDERR_FORWARD_MAX);
}

#[test]
fn bare_path_scan_rejects_nonexec_and_preserves_later_executable_on_dash_and_bash() {
    let dir = TestDir::new("omarchy-run-path-scan");
    dir.dir("usr/share/omarchy");
    dir.dir("empty-bin");
    dir.dir("nonexec-bin");
    dir.isolated_file("nonexec-bin/omarchy-dock", NONEXEC_DOCK_BODY);
    dir.dir("dir-bin/omarchy-dock");
    dir.dir("exec-bin");
    dir.script("exec-bin/omarchy-dock", LATER_EXEC_DOCK_SCRIPT);
    dir.dir("-dash-bin");
    dir.script("-dash-bin/omarchy-dock", LATER_EXEC_DOCK_SCRIPT);

    run_isolated(
        PATH_SCAN_CHILD,
        "unset",
        None,
        &[("FLEA_RUN_PATH_SCAN_ROOT", dir.path().as_os_str())],
    );
}

#[test]
fn isolated_bare_path_scan_cases() {
    let Some(root_os) = std::env::var_os("FLEA_RUN_PATH_SCAN_ROOT") else {
        return;
    };
    let root = PathBuf::from(root_os);
    std::env::set_current_dir(&root).unwrap();
    let sys_dir = root.join("usr/share/omarchy");
    let empty_bin = root.join("empty-bin");
    let nonexec_bin = root.join("nonexec-bin");
    let dir_bin = root.join("dir-bin");
    let exec_bin = root.join("exec-bin");
    let bare = Path::new("omarchy-dock");
    let dirs = (None, sys_dir.as_path());

    for sh in test_shells() {
        // 0644 bare name alone on PATH returns Err (126), never Ok(None).
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let err = run_before_in_with_env_and_nofile(
            bare,
            sh,
            dirs,
            ("pinned", &[]),
            nonexec_bin.as_os_str(),
            None,
            &mut rem,
        )
        .unwrap_err();
        assert!(err.contains("126"), "{sh:?} 0644: {err}");
        assert!(rem < DOCK_STDERR_FORWARD_MAX, "{sh:?} 0644 stderr");

        // Directory with bare name alone on PATH returns Err (126), never Ok(None).
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let err = run_before_in_with_env_and_nofile(
            bare,
            sh,
            dirs,
            ("pinned", &[]),
            dir_bin.as_os_str(),
            None,
            &mut rem,
        )
        .unwrap_err();
        assert!(err.contains("126"), "{sh:?} dir: {err}");

        // Later executable after earlier 0644 file, empty segment, and directory still runs.
        let combo =
            std::env::join_paths([nonexec_bin.as_path(), Path::new(""), &dir_bin, &exec_bin])
                .unwrap();
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let out = run_before_in_with_env_and_nofile(
            bare,
            sh,
            dirs,
            ("pinned", &["folio"]),
            &combo,
            None,
            &mut rem,
        )
        .unwrap()
        .expect("later executable should run");
        assert_eq!(out, b"later-exec:pinned folio\n", "{sh:?} combo");
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} combo stderr");

        // Trailing slash on PATH segment executes cleanly without doubling slashes.
        let mut slash_bin = exec_bin.as_os_str().to_os_string();
        slash_bin.push("/");
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let out = run_before_in_with_env_and_nofile(
            bare,
            sh,
            dirs,
            ("pinned", &["folio"]),
            &slash_bin,
            None,
            &mut rem,
        )
        .unwrap()
        .expect("trailing-slash executable should run");
        assert_eq!(out, b"later-exec:pinned folio\n", "{sh:?} trailing-slash");
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} trailing-slash stderr");

        // Relative PATH segment starting with '-' executes cleanly on both dash and bash.
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let out = run_before_in_with_env_and_nofile(
            bare,
            sh,
            dirs,
            ("pinned", &["folio"]),
            OsStr::new("-dash-bin"),
            None,
            &mut rem,
        )
        .unwrap()
        .expect("-dash-bin executable should run");
        assert_eq!(out, b"later-exec:pinned folio\n", "{sh:?} -dash-bin");
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} -dash-bin stderr");

        // Missing bare name, empty PATH, and empty program return Ok(None) with zero stderr.
        for (prog, path_env) in [
            (bare, empty_bin.as_os_str()),
            (bare, OsStr::new("")),
            (Path::new(""), exec_bin.as_os_str()),
        ] {
            let mut rem = DOCK_STDERR_FORWARD_MAX;
            let res = run_before_in_with_env_and_nofile(
                prog,
                sh,
                dirs,
                ("pinned", &[]),
                path_env,
                None,
                &mut rem,
            )
            .unwrap();
            assert!(res.is_none(), "{sh:?} {prog:?} {path_env:?}");
            assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} {prog:?} stderr");
        }
    }
}

#[test]
fn helper_printing_old_sentinel_and_exiting_127_is_never_skipped_on_dash_and_bash() {
    let dir = TestDir::new("omarchy-run-spoof-127");
    dir.dir("usr/share/omarchy");
    dir.dir("bin-stderr");
    dir.script("bin-stderr/omarchy-dock", SPOOF_STDERR_127_SCRIPT);
    dir.dir("bin-stdout");
    dir.script("bin-stdout/omarchy-dock", SPOOF_STDOUT_127_SCRIPT);
    dir.dir("bin-both");
    dir.script("bin-both/omarchy-dock", SPOOF_BOTH_127_SCRIPT);

    run_isolated(
        SPOOF_127_CHILD,
        "unset",
        None,
        &[("FLEA_RUN_SPOOF_ROOT", dir.path().as_os_str())],
    );
}

#[test]
fn isolated_spoofed_127_cases() {
    let Some(root_os) = std::env::var_os("FLEA_RUN_SPOOF_ROOT") else {
        return;
    };
    let root = PathBuf::from(root_os);
    let sys_dir = root.join("usr/share/omarchy");
    let dirs = (None, sys_dir.as_path());
    let cases = [
        ("bin-stderr", true),
        ("bin-stdout", false),
        ("bin-both", true),
    ];

    for sh in test_shells() {
        for (sub, expects_stderr) in cases {
            let bin_dir = root.join(sub);
            let abs = bin_dir.join("omarchy-dock");
            for prog in [abs.as_path(), Path::new("omarchy-dock")] {
                let mut rem = DOCK_STDERR_FORWARD_MAX;
                let err = run_before_in_with_env_and_nofile(
                    prog,
                    sh,
                    dirs,
                    ("pinned", &[]),
                    bin_dir.as_os_str(),
                    None,
                    &mut rem,
                )
                .unwrap_err();
                assert!(err.contains("127"), "{sh:?} {sub} {prog:?}: {err}");
                if expects_stderr {
                    assert!(
                        rem < DOCK_STDERR_FORWARD_MAX,
                        "{sh:?} {sub} {prog:?} stderr"
                    );
                } else {
                    assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} {sub} {prog:?} stderr");
                }
            }
        }
    }
}

#[test]
fn low_nofile_limit_10_preserves_miss_exec_and_nonexec_on_dash_and_bash() {
    let dir = TestDir::new("omarchy-run-nofile-10");
    dir.dir("usr/share/omarchy");
    dir.dir("nonexec-bin");
    dir.isolated_file("nonexec-bin/omarchy-dock", NONEXEC_DOCK_BODY);

    run_isolated(
        NOFILE_10_CHILD,
        "unset",
        None,
        &[("FLEA_RUN_NOFILE_ROOT", dir.path().as_os_str())],
    );
}

#[test]
fn isolated_low_nofile_cases() {
    let Some(root_os) = std::env::var_os("FLEA_RUN_NOFILE_ROOT") else {
        return;
    };
    let root = PathBuf::from(root_os);
    let sys_dir = root.join("usr/share/omarchy");
    let nonexec_bin = root.join("nonexec-bin");
    let dirs = (None, sys_dir.as_path());
    let sys_path = OsStr::new("/usr/bin:/bin");

    for sh in test_shells() {
        // Missing bare name under RLIMIT_NOFILE=10 returns Ok(None) with zero leaked stderr.
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let res = run_before_in_with_env_and_nofile(
            Path::new("nonexistent-omarchy-dock-nofile"),
            sh,
            dirs,
            ("pinned", &[]),
            sys_path,
            Some(10),
            &mut rem,
        )
        .unwrap();
        assert!(res.is_none(), "{sh:?} nofile missing");
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} nofile missing stderr");

        // Existing binary (env -i) under RLIMIT_NOFILE=10 succeeds cleanly.
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let out = run_before_in_with_env_and_nofile(
            Path::new("env"),
            sh,
            dirs,
            ("-i", &[]),
            sys_path,
            Some(10),
            &mut rem,
        )
        .unwrap()
        .expect("env -i under RLIMIT_NOFILE=10 should succeed");
        assert!(out.is_empty(), "{sh:?} nofile env stdout: {out:?}");
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} nofile env stderr");

        // Non-executable 0644 bare name under RLIMIT_NOFILE=10 returns Err(126), not Ok(None).
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let err = run_before_in_with_env_and_nofile(
            Path::new("omarchy-dock"),
            sh,
            dirs,
            ("pinned", &[]),
            nonexec_bin.as_os_str(),
            Some(10),
            &mut rem,
        )
        .unwrap_err();
        assert!(err.contains("126"), "{sh:?} nofile 0644: {err}");
        assert!(rem < DOCK_STDERR_FORWARD_MAX, "{sh:?} nofile 0644 stderr");
    }
}
