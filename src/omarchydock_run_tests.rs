use super::*;
use crate::backend::testdir::TestDir;
use flea::omarchydock::{build_dock_command, DOCK_SH};
use std::ffi::OsStr;
use std::process::Command;

#[path = "omarchydock_run_b_tests.rs"]
mod b_tests;

const RUN_SPAWN_CHILD: &str = "defaults::omarchydock::run_tests::isolated_run_spawn_mode";
const RUN_FALLBACK_CHILD: &str =
    "defaults::omarchydock::run_tests::isolated_run_before_fallback_and_args";

const STALLED_SH_SCRIPT: &str = "#!/bin/sh\nroot=${0%/*}\n\
printf '%s\\n' \"$$\" > \"$root/fallback.pgid.tmp\" && mv \"$root/fallback.pgid.tmp\" \"$root/fallback.pgid\"\n\
sleep 30 >/dev/null 2>&1 & p=$!\n\
printf '%s\\n' \"$p\" > \"$root/fallback.pid.tmp\" && mv \"$root/fallback.pid.tmp\" \"$root/fallback.pid\"\n\
wait\n";
const STALL_DOCK_SCRIPT: &str =
    "#!/bin/sh\nroot=${0%/*}\n: > \"$root/dock-reached\"\nprintf 'folio\\nchrome\\n'\n";
const POISON_SH_SCRIPT: &str = "#!/bin/sh\nroot=${0%/*}\n: > \"$root/shell-invoked\"\nexit 99\n";
const DIRECT_DOCK_SCRIPT: &str = "#!/bin/sh\nprintf 'direct:%s\\n' \"$*\"\n";
const EXIT_127_STDERR_SCRIPT: &str = "#!/bin/sh\nprintf 'dock-helper-127\\n' >&2\nexit 127\n";
const EXIT_127_QUIET_SCRIPT: &str = "#!/bin/sh\nexit 127\n";
const ARGV_ENV_DOCK_SCRIPT: &str = "#!/bin/sh\n\
printf 'OMARCHY=%s\\n' \"${OMARCHY_PATH-__UNSET__}\"\n\
for arg in \"$@\"; do printf 'ARG=%s\\n' \"$arg\"; done\n";

fn run_before_in(
    program: &Path,
    shell: &Path,
    explicit: bool,
    dirs: (Option<&Path>, &Path),
    args: (&str, &[&str]),
    deadline: Instant,
    stderr_rem: &mut usize,
) -> Result<Option<Vec<u8>>, String> {
    let (verb, pins) = args;
    run_spawned_before(verb, deadline, stderr_rem, || {
        let (cmd, miss_token) =
            build_dock_command(program, shell, explicit, dirs.0, dirs.1, verb, pins);
        spawn_dock_command(program, verb, pins, cmd, miss_token)
    })
}

struct DockChildGuard(Option<std::process::Child>);

impl DockChildGuard {
    fn finish(
        mut self,
        miss_token: Option<String>,
        verb: &str,
        deadline: Instant,
        stderr_rem: &mut usize,
    ) -> Result<Option<Vec<u8>>, String> {
        let child = self.0.take().expect("dock child held");
        finish_run_before(child, miss_token, verb, deadline, stderr_rem)
    }
}

impl Drop for DockChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = flea::procsignal::signal_group(child.id() as i32, flea::forkjail::SIGKILL);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct PgidGuard(Option<PathBuf>);

impl Drop for PgidGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take()
            && let Ok(text) = fs::read_to_string(path)
            && let Ok(pgid) = text.trim().parse::<i32>()
        {
            let _ = flea::procsignal::signal_group(pgid, flea::forkjail::SIGKILL);
        }
    }
}

fn wait_for_pid(pid_file: &Path, timeout: Duration) -> String {
    let started = Instant::now();
    while !pid_file.exists() {
        assert!(started.elapsed() < timeout, "pid file never published");
        std::thread::sleep(Duration::from_millis(5));
    }
    fs::read_to_string(pid_file).unwrap().trim().to_owned()
}

fn wait_pid_gone(pid: &str, timeout: Duration) -> bool {
    let proc_path = Path::new("/proc").join(pid.trim());
    let started = Instant::now();
    while proc_path.exists() && started.elapsed() < timeout {
        std::thread::sleep(Duration::from_millis(10));
    }
    !proc_path.exists()
}

fn run_isolated(test: &str, mode: &str, omarchy: Option<&OsStr>, extra: &[(&str, &OsStr)]) {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", test, "--nocapture"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin");
    if let Some(val) = omarchy {
        child.env("OMARCHY_PATH", val);
    }
    for &(k, v) in extra {
        child.env(k, v);
    }
    let output = child.output().unwrap();
    assert!(
        output.status.success(),
        "{test} mode={mode}: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn prefixed_path<'a>(dir: &TestDir, prefix: &'a str) -> (PathBuf, impl Fn(&str) -> String + 'a) {
    let root = if prefix.is_empty() {
        dir.path().to_path_buf()
    } else {
        dir.dir(prefix)
    };
    let rel = move |leaf: &str| {
        if prefix.is_empty() {
            leaf.to_string()
        } else {
            format!("{prefix}/{leaf}")
        }
    };
    (root, rel)
}

fn run_stalled_fallback_case(dir: &TestDir, prefix: &str) {
    let (root, rel) = prefixed_path(dir, prefix);
    let user_dir = dir.dir(&rel("home/.local/share/omarchy"));
    let sys_dir = dir.dir(&rel("usr/share/omarchy"));
    let dock = dir.script(&rel("omarchy-dock"), STALL_DOCK_SCRIPT);
    let stalled_sh = dir.script(&rel("stalled-sh"), STALLED_SH_SCRIPT);
    let pid_file = root.join("fallback.pid");
    let reached = root.join("dock-reached");

    // Synchronized process-group timeout and reaping check via RAII DockChildGuard.
    let (cmd, miss_token) = build_dock_command(
        &dock,
        &stalled_sh,
        false,
        Some(&user_dir),
        &sys_dir,
        "pinned",
        &[],
    );
    let (child, miss_token) = spawn_dock_command(&dock, "pinned", &[], cmd, miss_token)
        .unwrap()
        .expect("stalled fallback should spawn");
    let guard = DockChildGuard(Some(child));
    let pid = wait_for_pid(&pid_file, Duration::from_secs(5));
    let mut rem = DOCK_STDERR_FORWARD_MAX;
    let started = Instant::now();
    let dl = started + Duration::from_millis(120);
    let err = guard
        .finish(miss_token, "pinned", dl, &mut rem)
        .unwrap_err();
    assert_eq!(err, "dock: omarchy-dock pinned timed out");
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(wait_pid_gone(&pid, Duration::from_secs(2)));
    assert!(!reached.exists());
    assert_eq!(rem, DOCK_STDERR_FORWARD_MAX);

    // Direct run_before_in timeout path with RAII fallback PGID cleanup guard.
    let pgid_file = root.join("fallback.pgid");
    let _ = fs::remove_file(&pid_file);
    let _ = fs::remove_file(&pgid_file);
    let mut pgid_guard = PgidGuard(Some(pgid_file));
    let mut rem = DOCK_STDERR_FORWARD_MAX;
    let started = Instant::now();
    let dl = started + Duration::from_millis(120);
    let dirs = (Some(user_dir.as_path()), sys_dir.as_path());
    let res = run_before_in(
        &dock,
        &stalled_sh,
        false,
        dirs,
        ("pinned", &[]),
        dl,
        &mut rem,
    );
    assert_eq!(res.unwrap_err(), "dock: omarchy-dock pinned timed out");
    assert!(started.elapsed() < Duration::from_secs(2));
    if let Ok(pid) = fs::read_to_string(&pid_file) {
        assert!(wait_pid_gone(&pid, Duration::from_secs(2)));
    }
    pgid_guard.0 = None;
    assert!(!reached.exists());
    assert_eq!(rem, DOCK_STDERR_FORWARD_MAX);
}

#[test]
fn stalled_fallback_discovery_in_run_before_times_out_and_reaps_group() {
    let dir = TestDir::new("omarchy-run-stalled");
    run_stalled_fallback_case(&dir, "");
    run_stalled_fallback_case(&dir, "Casey's temp");
}

#[test]
fn explicit_omarchy_path_runs_dock_directly_without_wrapper_shell() {
    let dir = TestDir::new("omarchy-run-explicit");
    let dock = dir.script("omarchy-dock", DIRECT_DOCK_SCRIPT);
    let missing_shell = dir.join("missing-sh");
    let poison_shell = dir.script("poison-sh", POISON_SH_SCRIPT);
    let sys_dir = dir.dir("usr/share/omarchy");
    let args = ("pinned", ["folio", "Game Vibes"].as_slice());

    for shell in [&missing_shell, &poison_shell] {
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let dl = Instant::now() + Duration::from_secs(5);
        let res = run_before_in(&dock, shell, true, (None, &sys_dir), args, dl, &mut rem);
        let out = res.unwrap().expect("direct dock should succeed");
        assert_eq!(out, b"direct:pinned folio Game Vibes\n");
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX);
    }
    assert!(!dir.join("shell-invoked").exists());
}

#[test]
fn run_before_delegates_fallback_discovery_to_child_only_when_omarchy_path_unset_or_empty() {
    for mode in ["unset", "empty", "explicit"] {
        let dir = TestDir::new(&format!("omarchy-run-spawn-{mode}"));
        let home = dir.join("home");
        let missing = dir.join("missing-omarchy-dock");
        let explicit = dir.dir("custom-omarchy");
        let omarchy = match mode {
            "empty" => Some(OsStr::new("")),
            "explicit" => Some(explicit.as_os_str()),
            _ => None,
        };
        run_isolated(
            RUN_SPAWN_CHILD,
            mode,
            omarchy,
            &[
                ("HOME", home.as_os_str()),
                ("FLEA_RUN_MISSING_BIN", missing.as_os_str()),
                ("FLEA_RUN_SPAWN_MODE", OsStr::new(mode)),
            ],
        );
    }
}

#[test]
fn isolated_run_spawn_mode() {
    let Some(missing) = std::env::var_os("FLEA_RUN_MISSING_BIN") else {
        return;
    };
    let mode = std::env::var("FLEA_RUN_SPAWN_MODE").unwrap();
    let program = Path::new(&missing);
    if mode == "explicit" {
        assert!(
            spawn_run(program, "pinned", &[]).unwrap().is_none(),
            "explicit OMARCHY_PATH must invoke dock directly without a wrapper shell"
        );
    } else {
        let (child, miss_token) = spawn_run(program, "pinned", &[]).unwrap().expect(
            "unset or empty OMARCHY_PATH must run fallback discovery inside a bounded child",
        );
        assert!(miss_token.is_some());
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let dl = Instant::now() + Duration::from_secs(5);
        let out = DockChildGuard(Some(child))
            .finish(miss_token, "pinned", dl, &mut rem)
            .unwrap();
        assert!(out.is_none());
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX);
    }
}

#[test]
fn missing_and_failing_programs_preserve_parity_under_unset_or_empty_omarchy_path() {
    let dir = TestDir::new("omarchy-run-parity");
    let sys_dir = dir.dir("usr/share/omarchy");
    let missing_path = dir.join("missing-dock");
    let missing_bare = Path::new("nonexistent-omarchy-dock-sentinel");
    let non_exec = dir.file("non-exec-dock", "#!/bin/sh\necho hi\n");
    let exit_127_stderr = dir.script("exit-127-stderr", EXIT_127_STDERR_SCRIPT);
    let exit_127_quiet = dir.script("exit-127-quiet", EXIT_127_QUIET_SCRIPT);
    let missing_shell = dir.join("missing-sh");
    let sh = Path::new(DOCK_SH);
    let run = |prog: &Path, shell: &Path, rem: &mut usize| {
        let dl = Instant::now() + Duration::from_secs(5);
        let dirs = (None, sys_dir.as_path());
        run_before_in(prog, shell, false, dirs, ("pinned", &[]), dl, rem)
    };

    for missing in [missing_path.as_path(), missing_bare] {
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        assert!(run(missing, sh, &mut rem).unwrap().is_none());
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX);
    }
    let mut rem = DOCK_STDERR_FORWARD_MAX;
    let err = run(&non_exec, sh, &mut rem).unwrap_err();
    assert!(err.contains("could not finish"), "{err}");
    let mut rem = DOCK_STDERR_FORWARD_MAX;
    let err = run(&exit_127_stderr, sh, &mut rem).unwrap_err();
    assert!(err.contains("127"), "{err}");
    assert!(rem < DOCK_STDERR_FORWARD_MAX);
    let mut rem = DOCK_STDERR_FORWARD_MAX;
    let err = run(&exit_127_quiet, sh, &mut rem).unwrap_err();
    assert!(err.contains("127"), "{err}");
    assert_eq!(rem, DOCK_STDERR_FORWARD_MAX);

    // Missing /bin/sh falls back to direct spawn: missing dock skips, non-exec errors.
    let mut rem = DOCK_STDERR_FORWARD_MAX;
    assert!(run(&missing_path, &missing_shell, &mut rem)
        .unwrap()
        .is_none());
    assert_eq!(rem, DOCK_STDERR_FORWARD_MAX);
    let err = run(&non_exec, &missing_shell, &mut rem).unwrap_err();
    assert!(err.contains("could not run"), "{err}");
}

#[test]
fn unset_or_empty_omarchy_path_fallback_precedence_and_verbatim_args_in_run_before() {
    for prefix in ["", "Casey's temp"] {
        let dir = TestDir::new("omarchy-run-fallback");
        let (root, rel) = prefixed_path(&dir, prefix);
        dir.dir(&rel("home/.local/share/omarchy"));
        dir.dir(&rel("usr/share/omarchy"));
        dir.file(&rel("file-user"), "not a dir\n");
        dir.script(&rel("argv-dock"), ARGV_ENV_DOCK_SCRIPT);

        for mode in ["unset", "empty"] {
            let omarchy = (mode == "empty").then_some(OsStr::new(""));
            run_isolated(
                RUN_FALLBACK_CHILD,
                mode,
                omarchy,
                &[
                    ("FLEA_RUN_FALLBACK_ROOT", root.as_os_str()),
                    ("FLEA_RUN_FALLBACK_MODE", OsStr::new(mode)),
                ],
            );
        }
    }
}

#[test]
fn isolated_run_before_fallback_and_args() {
    let Some(root_os) = std::env::var_os("FLEA_RUN_FALLBACK_ROOT") else {
        return;
    };
    let root = PathBuf::from(root_os);
    let mode = std::env::var("FLEA_RUN_FALLBACK_MODE").unwrap();
    let user_dir = root.join("home/.local/share/omarchy");
    let sys_dir = root.join("usr/share/omarchy");
    let missing_user = root.join("missing-user");
    let missing_sys = root.join("missing-sys");
    let file_user = root.join("file-user");
    let dock = root.join("argv-dock");
    let pins = ["folio", "Game Vibes", "Casey's App", "$HOME", "*"];
    let user_str = user_dir.to_string_lossy();
    let sys_str = sys_dir.to_string_lossy();
    let absent = if mode == "empty" { "" } else { "__UNSET__" };
    let sh = Path::new(DOCK_SH);
    let cases: [(&str, Option<&Path>, &Path, &str); 5] = [
        ("user-present", Some(&user_dir), &sys_dir, &user_str),
        ("user-missing", Some(&missing_user), &sys_dir, &sys_str),
        ("user-file", Some(&file_user), &sys_dir, &sys_str),
        ("no-home", None, &sys_dir, &sys_str),
        ("both-missing", Some(&missing_user), &missing_sys, absent),
    ];

    for (label, user, sys, expected) in cases {
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let dl = Instant::now() + Duration::from_secs(5);
        let res = run_before_in(
            &dock,
            sh,
            false,
            (user, sys),
            ("pinned", &pins),
            dl,
            &mut rem,
        );
        let out = res.unwrap().expect("argv dock should succeed");
        let want = format!(
            "OMARCHY={expected}\nARG=pinned\nARG=folio\nARG=Game Vibes\nARG=Casey's App\nARG=$HOME\nARG=*\n"
        );
        assert_eq!(String::from_utf8(out).unwrap(), want, "{mode}:{label}");
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX);
    }
}
