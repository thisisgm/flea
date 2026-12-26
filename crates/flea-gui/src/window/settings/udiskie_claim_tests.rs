use super::*;
use std::{
    fs,
    path::Path,
    process::Stdio,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CHILD: &str = "window::settings::claim::udiskie_tests::isolated_udiskie";

fn script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    flea::executable_file::write(&path, &fs::read(&path).unwrap(), 0o700).unwrap();
}

fn run(case: &str) {
    run_child(case, CHILD);
}

pub(super) fn run_child(case: &str, child: &str) {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = workspace.join(format!(
        ".superpowers/issue694/udiskie-{case}-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir_all(root.join("bin")).unwrap();
    fs::create_dir_all(root.join("config")).unwrap();
    fs::write(root.join(".flea-test-sandbox"), "issue694 drive test\n").unwrap();
    script(
        &root,
        "flea",
        r#"printf '%s\n' "$@" > "$ISSUE694_ROOT/flea.args"
case "$ISSUE694_CASE" in
    claim) /bin/mkdir -p "$XDG_CONFIG_HOME/udiskie"; printf '%s' "$ISSUE694_RULE" > "$XDG_CONFIG_HOME/udiskie/config.yml" ;;
    release) /bin/rm -f "$XDG_CONFIG_HOME/udiskie/config.yml" ;;
    refused) printf '%s\n' 'flea: udiskie refused' >&2; exit 1 ;;
    status) exit 7 ;;
    yourself|unreturned|shell-unreturned)
        /bin/mkdir -p "$XDG_CONFIG_HOME/udiskie"; printf '%s' "$ISSUE694_RULE" > "$XDG_CONFIG_HOME/udiskie/config.yml"
        [ "$ISSUE694_CASE" = yourself ] && { printf 'udiskie: written, %sudiskie\n' "$ISSUE694_YOURSELF"; exit 0; }
        printf '%s\n' 'flea: udiskie did not come back' >&2; exit 1 ;;
    shell-*)
        [ "$1" = --udiskie ] || exit 0
        if [ "$2" = off ]; then /bin/rm -f "$XDG_CONFIG_HOME/udiskie/config.yml"; exit 0; fi
        /bin/mkdir -p "$XDG_CONFIG_HOME/udiskie"; printf '%s' "$ISSUE694_RULE" > "$XDG_CONFIG_HOME/udiskie/config.yml" ;;
esac"#,
    );
    script(&root, "udiskie", "[ \"$1\" = -c ] && read -r _\nexit 0");
    script(&root, "xdg-mime", "echo com.thisisgm.flea.desktop");
    script(&root, "systemctl", "exit 0");
    let rule = flea::udiskierule::rule_text();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", child, "--nocapture"])
        .env_clear()
        .env("PATH", root.join("bin"))
        .env("HOME", &root)
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("ISSUE694_ROOT", &root)
        .env("ISSUE694_CASE", case)
        .env("ISSUE694_RULE", rule)
        .env("ISSUE694_YOURSELF", flea::udiskierule::RESTART_YOURSELF)
        .env("FLEA_BIN", root.join("bin/flea"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(20) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("{case}: udiskie_completed exceeded 20 seconds");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{case}: {}\n{}\nevidence: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        root.display()
    );
}

#[test]
fn isolated_udiskie() {
    let Ok(case) = std::env::var("ISSUE694_CASE") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("ISSUE694_ROOT").unwrap());
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let mut drive = Udiskie {
        facts: Some(flea::udiskierule::Facts {
            installed: true,
            ..Default::default()
        }),
        ..Udiskie::default()
    };
    if case == "release" {
        fs::create_dir_all(root.join("config/udiskie")).unwrap();
        fs::write(root.join("config/udiskie/config.yml"), feat_rule()).unwrap();
        drive.facts = Some(flea::udiskierule::inspect());
        assert!(drive.on());
    }
    assert_eq!(drive.start(), Some(case != "release"));
    let binary = root.join("bin").join(if case == "unstarted" {
        "missing"
    } else {
        "flea"
    });
    let drive = udiskie_completed(drive, binary);
    assert!(!drive.running);
    if case == "unstarted" {
        assert_eq!(
            drive.note,
            Some((
                Text::args("settings.default.unstarted", vec![Text::data("missing")]),
                Role::Error,
            ))
        );
        assert!(!root.join("flea.args").exists());
        return;
    }
    assert_eq!(
        fs::read_to_string(root.join("flea.args")).unwrap(),
        if case == "release" {
            "--udiskie\noff\n"
        } else {
            "--udiskie\n"
        }
    );
    match case.as_str() {
        "claim" => {
            assert!(drive.on());
            assert_eq!(drive.note, None);
        }
        "release" => {
            assert!(!drive.on());
            assert_eq!(drive.note, None);
        }
        // The config is in place either way; what is still owed is said, never "no longer prompts".
        "yourself" => {
            assert!(drive.on());
            assert_eq!(
                drive.note,
                Some((
                    Text::Key("settings.default.udiskie_restart"),
                    Role::Foreground
                ))
            );
        }
        "unreturned" => {
            assert!(
                drive.on(),
                "the switch follows the file the failed run wrote"
            );
            assert_eq!(
                drive.note,
                Some((Text::data("udiskie did not come back"), Role::Error))
            );
            assert_eq!(
                drive.clone().start(),
                Some(false),
                "the next press undoes it"
            );
        }
        "refused" => {
            assert!(!drive.on());
            assert_eq!(
                drive.note,
                Some((Text::data("udiskie refused"), Role::Error))
            );
        }
        "status" => {
            assert_eq!(
                drive.note,
                Some((
                    Text::args("settings.default.udiskie_exited", vec![Text::data("7")]),
                    Role::Error,
                ))
            );
        }
        _ => panic!("unknown case {case}"),
    }
}

fn feat_rule() -> String {
    flea::udiskierule::rule_text()
}

#[test]
fn successful_run_cases() {
    for case in [
        "claim",
        "release",
        "refused",
        "status",
        "unstarted",
        "yourself",
        "unreturned",
    ] {
        run(case);
    }
}
