use super::*;
use flea::omarchydock::dock_command_with_omarchy;

const EXPORTED_TOK_CHILD: &str =
    "defaults::omarchydock::run_tests::b_tests::c_tests::isolated_exported_tok_cases";
const EMPTY_PATH_CHILD: &str =
    "defaults::omarchydock::run_tests::b_tests::c_tests::isolated_empty_path_cwd_cases";
const LOCALE_C_CHILD: &str =
    "defaults::omarchydock::run_tests::b_tests::c_tests::isolated_portable_c_locale_cases";

const ECHO_TOK_127_SCRIPT: &str = "#!/bin/sh\nprintf '%s\\n' \"${tok-unset}\"\nexit 127\n";
const INSPECT_TOK_ENV_SCRIPT: &str = "#!/bin/sh\n\
printf 'TOK=%s\\nPROG=%s\\nUSER_DIR=%s\\nSYS_DIR=%s\\n' \
\"${tok-unset}\" \"${prog-unset}\" \"${user_dir-unset}\" \"${sys_dir-unset}\"\n\
/usr/bin/env\n\
for a in \"$@\"; do printf 'ARG=%s\\n' \"$a\"; done\n";
const CWD_EXEC_DOCK_SCRIPT: &str = "#!/bin/sh\nprintf 'cwd-exec:%s\\n' \"$*\"\n";
const LOCALE_INSPECT_SCRIPT: &str = "#!/bin/sh\n\
printf 'LC_ALL=%s\\nLANGUAGE=%s\\n' \"${LC_ALL-unset}\" \"${LANGUAGE-unset}\"\n";

fn run_with_cwd_and_env(
    target: (&Path, &Path, bool),
    dirs: (Option<&Path>, &Path),
    args: (&str, &[&str]),
    cwd: Option<&Path>,
    envs: &[(&str, &OsStr)],
    stderr_rem: &mut usize,
) -> Result<Option<Vec<u8>>, String> {
    let (program, shell, explicit) = target;
    let (verb, pins) = args;
    let deadline = Instant::now() + Duration::from_secs(5);
    run_spawned_before(verb, deadline, stderr_rem, || {
        let (mut cmd, miss_token) =
            build_dock_command(program, shell, explicit, dirs.0, dirs.1, verb, pins);
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        for &(k, v) in envs {
            cmd.env(k, v);
        }
        spawn_dock_command(program, verb, pins, cmd, miss_token)
    })
}

#[test]
fn exported_tok_env_is_preserved_and_exit_127_is_never_skipped_on_dash_and_bash() {
    let dir = TestDir::new("omarchy-run-exported-tok");
    dir.dir("usr/share/omarchy");
    dir.dir("empty-bin");
    dir.dir("bin-127");
    dir.script("bin-127/omarchy-dock", ECHO_TOK_127_SCRIPT);
    dir.dir("bin-ok");
    dir.script("bin-ok/omarchy-dock", INSPECT_TOK_ENV_SCRIPT);

    run_isolated(
        EXPORTED_TOK_CHILD,
        "unset",
        None,
        &[
            ("FLEA_RUN_EXPORTED_TOK_ROOT", dir.path().as_os_str()),
            ("tok", OsStr::new("caller-value")),
            ("prog", OsStr::new("caller-prog")),
            ("user_dir", OsStr::new("caller-user")),
            ("sys_dir", OsStr::new("caller-sys")),
        ],
    );
}

#[test]
fn isolated_exported_tok_cases() {
    let Some(root_os) = std::env::var_os("FLEA_RUN_EXPORTED_TOK_ROOT") else {
        return;
    };
    let root = PathBuf::from(root_os);
    let sys_dir = root.join("usr/share/omarchy");
    let empty_bin = root.join("empty-bin");
    let bin_127 = root.join("bin-127");
    let bin_ok = root.join("bin-ok");
    let missing_abs = root.join("missing-dock");
    let dirs = (None, sys_dir.as_path());

    for sh in test_shells() {
        let abs_127 = bin_127.join("omarchy-dock");
        for prog in [Path::new("omarchy-dock"), abs_127.as_path()] {
            let mut rem = DOCK_STDERR_FORWARD_MAX;
            let err = run_before_in_with_env_and_nofile(
                prog,
                sh,
                dirs,
                ("pinned", &["folio"]),
                bin_127.as_os_str(),
                None,
                &mut rem,
            )
            .unwrap_err();
            assert!(err.contains("127"), "{sh:?} {prog:?}: {err}");
            assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} {prog:?} stderr");
        }

        let abs_ok = bin_ok.join("omarchy-dock");
        for prog in [Path::new("omarchy-dock"), abs_ok.as_path()] {
            let mut rem = DOCK_STDERR_FORWARD_MAX;
            let out = run_before_in_with_env_and_nofile(
                prog,
                sh,
                dirs,
                ("pinned", &["folio", "Game Vibes"]),
                bin_ok.as_os_str(),
                None,
                &mut rem,
            )
            .unwrap()
            .expect("helper with exported tok should succeed");
            let text = String::from_utf8(out).unwrap();
            let prefix =
                "TOK=caller-value\nPROG=caller-prog\nUSER_DIR=caller-user\nSYS_DIR=caller-sys\n";
            assert!(text.starts_with(prefix), "{sh:?} {prog:?}: {text}");
            assert!(
                text.lines().any(|l| l == "tok=caller-value"),
                "{sh:?} {prog:?} missing exported tok in env: {text}"
            );
            assert!(
                !text.contains("flea-dock-miss-"),
                "{sh:?} {prog:?} leaked miss token: {text}"
            );
            let args: Vec<&str> = text.lines().filter(|l| l.starts_with("ARG=")).collect();
            assert_eq!(
                args,
                vec!["ARG=pinned", "ARG=folio", "ARG=Game Vibes"],
                "{sh:?} {prog:?} args"
            );
            assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} {prog:?} ok stderr");
        }

        for prog in [Path::new("omarchy-dock"), missing_abs.as_path()] {
            let mut rem = DOCK_STDERR_FORWARD_MAX;
            let res = run_before_in_with_env_and_nofile(
                prog,
                sh,
                dirs,
                ("pinned", &[]),
                empty_bin.as_os_str(),
                None,
                &mut rem,
            )
            .unwrap();
            assert!(res.is_none(), "{sh:?} missing {prog:?}");
            assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} missing stderr");
        }
    }
}

#[test]
fn empty_path_executes_cwd_helper_and_skips_absent_on_dash_and_bash() {
    let dir = TestDir::new("omarchy-run-empty-path");
    dir.dir("usr/share/omarchy");
    dir.dir("cwd-exec");
    dir.script("cwd-exec/omarchy-dock", CWD_EXEC_DOCK_SCRIPT);
    dir.dir("cwd-nonexec");
    dir.isolated_file("cwd-nonexec/omarchy-dock", NONEXEC_DOCK_BODY);
    dir.dir("cwd-empty");

    run_isolated(
        EMPTY_PATH_CHILD,
        "unset",
        None,
        &[("FLEA_RUN_EMPTY_PATH_ROOT", dir.path().as_os_str())],
    );
}

#[test]
fn isolated_empty_path_cwd_cases() {
    let Some(root_os) = std::env::var_os("FLEA_RUN_EMPTY_PATH_ROOT") else {
        return;
    };
    let root = PathBuf::from(root_os);
    let sys_dir = root.join("usr/share/omarchy");
    let cwd_exec = root.join("cwd-exec");
    let cwd_nonexec = root.join("cwd-nonexec");
    let cwd_empty = root.join("cwd-empty");
    let bare = Path::new("omarchy-dock");
    let dirs = (None, sys_dir.as_path());
    let empty_path = [("PATH", OsStr::new(""))];

    let mut direct_rem = DOCK_STDERR_FORWARD_MAX;
    let direct_out = run_with_cwd_and_env(
        (bare, Path::new(DOCK_SH), true),
        dirs,
        ("pinned", &["folio"]),
        Some(&cwd_exec),
        &empty_path,
        &mut direct_rem,
    )
    .unwrap()
    .expect("direct empty PATH should execute ./omarchy-dock");
    assert_eq!(direct_out, b"cwd-exec:pinned folio\n");
    assert_eq!(direct_rem, DOCK_STDERR_FORWARD_MAX);

    for sh in test_shells() {
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let out = run_with_cwd_and_env(
            (bare, sh, false),
            dirs,
            ("pinned", &["folio"]),
            Some(&cwd_exec),
            &empty_path,
            &mut rem,
        )
        .unwrap()
        .expect("wrapped empty PATH should execute ./omarchy-dock");
        assert_eq!(out, direct_out, "{sh:?} empty PATH exec");
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} empty PATH stderr");

        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let err = run_with_cwd_and_env(
            (bare, sh, false),
            dirs,
            ("pinned", &[]),
            Some(&cwd_nonexec),
            &empty_path,
            &mut rem,
        )
        .unwrap_err();
        assert!(err.contains("126"), "{sh:?} empty PATH 0644: {err}");
        assert!(rem < DOCK_STDERR_FORWARD_MAX, "{sh:?} empty PATH 0644 err");

        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let missing = run_with_cwd_and_env(
            (bare, sh, false),
            dirs,
            ("pinned", &[]),
            Some(&cwd_empty),
            &empty_path,
            &mut rem,
        )
        .unwrap();
        assert!(missing.is_none(), "{sh:?} empty PATH absent");
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} empty PATH absent err");
    }
}

#[test]
fn portable_c_locale_avoids_bash_warning_and_sets_c_locale() {
    let dir = TestDir::new("omarchy-run-locale-c");
    dir.dir("usr/share/omarchy");
    dir.dir("empty-locpath");
    dir.dir("empty-bin");
    dir.dir("bin-locale");
    dir.script("bin-locale/omarchy-dock", LOCALE_INSPECT_SCRIPT);

    run_isolated(
        LOCALE_C_CHILD,
        "unset",
        None,
        &[
            ("FLEA_RUN_LOCALE_ROOT", dir.path().as_os_str()),
            ("LOCPATH", dir.join("empty-locpath").as_os_str()),
            ("LC_ALL", OsStr::new("C.UTF-8")),
            ("LANGUAGE", OsStr::new("fr_FR:en")),
        ],
    );
}

#[test]
fn isolated_portable_c_locale_cases() {
    let Some(root_os) = std::env::var_os("FLEA_RUN_LOCALE_ROOT") else {
        return;
    };
    let root = PathBuf::from(root_os);
    let sys_dir = root.join("usr/share/omarchy");
    let empty_locpath = root.join("empty-locpath");
    let empty_bin = root.join("empty-bin");
    let bin_locale = root.join("bin-locale");
    let helper = bin_locale.join("omarchy-dock");
    let bare = Path::new("omarchy-dock");
    let dirs = (None, sys_dir.as_path());
    let want = b"LC_ALL=C\nLANGUAGE=unset\n";

    let missing_envs = [
        ("PATH", empty_bin.as_os_str()),
        ("LOCPATH", empty_locpath.as_os_str()),
    ];
    let present_envs = [
        ("PATH", bin_locale.as_os_str()),
        ("LOCPATH", empty_locpath.as_os_str()),
    ];

    for sh in test_shells() {
        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let missing = run_with_cwd_and_env(
            (bare, sh, false),
            dirs,
            ("pinned", &[]),
            None,
            &missing_envs,
            &mut rem,
        )
        .unwrap();
        assert!(missing.is_none(), "{sh:?} missing with LOCPATH");
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} locale stderr");

        let mut rem = DOCK_STDERR_FORWARD_MAX;
        let out = run_with_cwd_and_env(
            (bare, sh, false),
            dirs,
            ("pinned", &[]),
            None,
            &present_envs,
            &mut rem,
        )
        .unwrap()
        .expect("wrapped helper should run with LC_ALL=C");
        assert_eq!(out, want, "{sh:?} wrapped locale env");
        assert_eq!(rem, DOCK_STDERR_FORWARD_MAX, "{sh:?} wrapped locale err");
    }

    let mut direct_rem = DOCK_STDERR_FORWARD_MAX;
    let direct_out = run_with_cwd_and_env(
        (&helper, Path::new(DOCK_SH), true),
        dirs,
        ("pinned", &[]),
        None,
        &present_envs,
        &mut direct_rem,
    )
    .unwrap()
    .expect("direct helper should run with LC_ALL=C");
    assert_eq!(direct_out, want, "direct locale env");
    assert_eq!(direct_rem, DOCK_STDERR_FORWARD_MAX);

    let cmd_out = dock_command_with_omarchy(&helper, Some(&sys_dir))
        .env("LOCPATH", &empty_locpath)
        .output()
        .unwrap();
    assert!(cmd_out.status.success());
    assert!(cmd_out.stderr.is_empty(), "{:?}", cmd_out.stderr);
    assert_eq!(cmd_out.stdout, want);
}
