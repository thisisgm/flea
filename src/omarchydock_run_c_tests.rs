use super::*;

const EXPORTED_TOK_CHILD: &str =
    "defaults::omarchydock::run_tests::b_tests::c_tests::isolated_exported_tok_cases";

const ECHO_TOK_127_SCRIPT: &str = "#!/bin/sh\nprintf '%s\\n' \"${tok-unset}\"\nexit 127\n";
const INSPECT_TOK_ENV_SCRIPT: &str = "#!/bin/sh\n\
printf 'TOK=%s\\nPROG=%s\\nUSER_DIR=%s\\nSYS_DIR=%s\\n' \
\"${tok-unset}\" \"${prog-unset}\" \"${user_dir-unset}\" \"${sys_dir-unset}\"\n\
/usr/bin/env\n\
for a in \"$@\"; do printf 'ARG=%s\\n' \"$a\"; done\n";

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
