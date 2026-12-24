use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::{symlink, PermissionsExt};

#[path = "udiskierule/restart_tests.rs"]
mod restart_step;

// Every entry under the sandbox with its bytes, so set then restore can be compared whole.
fn tree(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in fs::read_dir(&at).expect("read_dir").flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path.clone());
                out.push((path, None));
            } else {
                out.push((path.clone(), Some(fs::read(&path).expect("read"))));
            }
        }
    }
    out.sort();
    out
}

fn line(outcome: &Outcome) -> &str {
    match outcome {
        Outcome::Changed(l) | Outcome::Unchanged(l) => l,
    }
}

fn omarchy() -> Running {
    Running {
        pid: 1,
        args: vec![
            "--automount".into(),
            "--no-notify".into(),
            "--no-tray".into(),
        ],
        config: None,
    }
}

#[test]
fn a_config_home_with_no_udiskie_folder_takes_the_rule_and_a_second_claim_changes_nothing() {
    let home = TestDir::new("udiskierule-fresh");
    let dir = home.join("udiskie");
    let first = claim_in(&dir).expect("claim");
    assert!(matches!(first, Outcome::Changed(_)), "{:?}", first);
    assert!(line(&first).contains(&dir.join("config.yml").display().to_string()));
    let path = dir.join("config.yml");
    assert_eq!(fs::read_to_string(&path).expect("written"), rule_text());
    assert_eq!(
        fs::metadata(&path).expect("meta").permissions().mode() & 0o777,
        0o644
    );
    let written = tree(home.path());
    let second = claim_in(&dir).expect("second claim");
    assert_eq!(
        second,
        Outcome::Unchanged(format!("udiskie: already Flea's, in {}", path.display()))
    );
    assert_eq!(
        tree(home.path()),
        written,
        "a second claim rewrites nothing"
    );
}

#[test]
fn the_release_puts_the_config_home_back_exactly_as_it_was() {
    let home = TestDir::new("udiskierule-restore");
    let dir = home.join("udiskie");
    let before = tree(home.path());
    claim_in(&dir).expect("claim");
    assert_ne!(tree(home.path()), before);
    let released = release_in(&dir).expect("release");
    assert_eq!(
        released,
        Outcome::Changed(format!(
            "udiskie: Flea's rule and its folder removed from {}, so udiskie prompts for a locked drive again",
            dir.join("config.yml").display()
        ))
    );
    assert_eq!(
        tree(home.path()),
        before,
        "the folder the claim created is gone too"
    );
    let again = release_in(&dir).expect("second release");
    assert!(
        matches!(again, Outcome::Unchanged(_)) && line(&again).contains("nothing to undo"),
        "{:?}",
        again
    );
}

#[test]
fn release_preserves_a_config_replaced_after_the_ownership_check() {
    let home = TestDir::new("udiskierule-replaced");
    let dir = home.join("udiskie");
    claim_in(&dir).expect("claim");
    let config = dir.join("config.yml");
    let saved = dir.join("editor-save");
    let theirs = "program_options:\n  tray: true\n";
    fs::write(&saved, theirs).expect("stage editor save");

    let outcome = release_in_with(&dir, || {
        fs::rename(&saved, &config).expect("editor replaces config");
    })
    .expect("release");

    assert_eq!(fs::read_to_string(&config).expect("kept editor save"), theirs);
    assert!(matches!(outcome, Outcome::Unchanged(_)), "{outcome:?}");
    assert_eq!(fs::read_dir(&dir).expect("config dir").count(), 1);
}

#[test]
fn release_preserves_an_in_place_save_after_the_ownership_check() {
    let home = TestDir::new("udiskierule-in-place-save");
    let dir = home.join("udiskie");
    claim_in(&dir).expect("claim");
    let config = dir.join("config.yml");
    let original = fs::metadata(&config).expect("original config").ino();
    let theirs = "program_options:\n  tray: true\n";

    let outcome = release_in_with(&dir, || {
        fs::write(&config, theirs).expect("editor writes in place");
        assert_eq!(fs::metadata(&config).unwrap().ino(), original);
    })
    .expect("release");

    assert_eq!(outcome, Outcome::Unchanged(changed_since(&config)));
    assert_eq!(fs::read_to_string(&config).expect("kept editor save"), theirs);
    assert_eq!(fs::metadata(&config).unwrap().ino(), original);
    assert_eq!(fs::read_dir(&dir).expect("config dir").count(), 1);
}

#[test]
fn release_preserves_a_replacement_with_identical_rule_text() {
    let home = TestDir::new("udiskierule-identical-replacement");
    let dir = home.join("udiskie");
    claim_in(&dir).expect("claim");
    let config = dir.join("config.yml");
    let saved = dir.join("editor-save");
    let text = rule_text();
    fs::write(&saved, &text).expect("stage identical editor save");
    let replacement = fs::metadata(&saved).expect("replacement config").ino();
    assert_ne!(fs::metadata(&config).unwrap().ino(), replacement);

    let outcome = release_in_with(&dir, || {
        fs::rename(&saved, &config).expect("editor replaces config");
    })
    .expect("release");

    assert_eq!(outcome, Outcome::Unchanged(changed_since(&config)));
    assert_eq!(fs::read_to_string(&config).expect("kept editor save"), text);
    assert_eq!(fs::metadata(&config).unwrap().ino(), replacement);
    assert_eq!(fs::read_dir(&dir).expect("config dir").count(), 1);
}

#[test]
fn release_preserves_a_symlink_and_its_rule_text_target() {
    let home = TestDir::new("udiskierule-symlink");
    let dir = home.dir("udiskie");
    let config = dir.join("config.yml");
    let text = rule_text();
    let target = home.file("target.yml", &text);
    symlink(&target, &config).expect("link config to target");
    let link_inode = config.symlink_metadata().expect("original link").ino();
    let target_inode = target.symlink_metadata().expect("original target").ino();

    let outcome = release_in(&dir).expect("release");

    assert_eq!(outcome, Outcome::Unchanged(left_config(&config)));
    assert_eq!(fs::read_link(&config).expect("kept symlink"), target);
    assert_eq!(config.symlink_metadata().unwrap().ino(), link_inode);
    let meta = target.symlink_metadata().expect("kept target");
    assert!(meta.is_file());
    assert_eq!(meta.ino(), target_inode);
    assert_eq!(fs::read_to_string(&target).expect("kept target text"), text);
}

#[test]
fn a_release_keeps_a_folder_that_holds_a_file_of_the_users() {
    let home = TestDir::new("udiskierule-keepdir");
    let dir = home.dir("udiskie");
    fs::write(dir.join("notes.txt"), "mine\n").expect("user file");
    claim_in(&dir).expect("claim");
    let released = release_in(&dir).expect("release");
    assert!(
        line(&released).starts_with("udiskie: Flea's rule removed from "),
        "{:?}",
        released
    );
    assert_eq!(
        fs::read_to_string(dir.join("notes.txt")).expect("kept"),
        "mine\n"
    );
    assert!(!dir.join("config.yml").exists());
}

#[test]
fn a_config_the_user_wrote_is_left_alone_by_the_claim_and_the_release() {
    for name in ["config.yml", "config.json"] {
        let home = TestDir::new("udiskierule-users");
        let dir = home.dir("udiskie");
        let theirs = "program_options:\n  tray: true\n";
        fs::write(dir.join(name), theirs).expect("user config");
        let before = tree(home.path());
        let claimed = claim_in(&dir).expect("claim");
        assert!(
            matches!(claimed, Outcome::Unchanged(_)),
            "{}: {:?}",
            name,
            claimed
        );
        assert!(
            line(&claimed).contains("Flea did not write it, so it was left alone"),
            "{:?}",
            claimed
        );
        // The rule the user adds by hand, in the file's own language and without Flea's comment lines.
        let rule = if name == "config.json" {
            r#""device_config": [{"is_crypto": true, "is_unlocked": false, "automount": false}]"#
        } else {
            "device_config:\n- is_crypto: true\n  is_unlocked: false\n  automount: false"
        };
        assert!(line(&claimed).ends_with(rule), "{}: {:?}", name, claimed);
        assert!(matches!(
            release_in(&dir).expect("release"),
            Outcome::Unchanged(_)
        ));
        assert_eq!(
            tree(home.path()),
            before,
            "{} and its folder are as the user left them",
            name
        );
    }
}

#[test]
fn a_flea_file_the_user_added_to_is_kept_by_the_claim_and_the_release() {
    let home = TestDir::new("udiskierule-edited");
    let dir = home.dir("udiskie");
    fs::write(
        dir.join("config.yml"),
        format!("{}program_options:\n  tray: true\n", rule_text()),
    )
    .expect("edited rule");
    let before = tree(home.path());
    let claimed = claim_in(&dir).expect("claim");
    assert!(
        matches!(claimed, Outcome::Unchanged(_))
            && line(&claimed).contains("changed after Flea wrote it"),
        "{:?}",
        claimed
    );
    let released = release_in(&dir).expect("release");
    assert!(
        matches!(released, Outcome::Unchanged(_))
            && line(&released).contains("changed after Flea wrote it")
            && line(&released)
                .contains("remove the device_config entry Flea wrote if it is still there"),
        "{:?}",
        released
    );
    assert_eq!(tree(home.path()), before, "the user's lines survive both");
}

#[test]
fn a_box_with_no_udiskie_or_one_reading_another_config_gets_nothing_written() {
    let home = TestDir::new("udiskierule-absent");
    let dir = home.join("udiskie");
    let before = tree(home.path());
    let absent = claim_for(&dir, false, &[]).expect("absent");
    assert_eq!(
        absent,
        Outcome::Unchanged(
            "udiskie: skipped, it is not installed, so nothing else asks for a drive's passphrase"
                .into()
        )
    );
    for args in [
        &["-C"][..],
        &["--no-config"],
        &["-c", "/etc/udiskie.yml"],
        &["-c/etc/udiskie.yml"],
        &["--config=/etc/udiskie.yml"],
        &["--config", "x"],
    ] {
        let elsewhere = Running {
            pid: 2,
            args: args.iter().map(|a| a.to_string()).collect(),
            config: None,
        };
        let skipped = claim_for(&dir, true, &[elsewhere]).expect("elsewhere");
        assert!(
            line(&skipped).contains("add this rule to its own config instead"),
            "{:?}: {:?}",
            args,
            skipped
        );
    }
    assert_eq!(tree(home.path()), before);
    // Omarchy's own command line reads the default config, so the rule goes in.
    assert!(matches!(
        claim_for(&dir, true, &[omarchy()]).expect("omarchy"),
        Outcome::Changed(_)
    ));
}

#[test]
fn the_rule_turns_automount_off_for_a_locked_container_only() {
    let text = rule_text();
    assert!(text.starts_with(MARK));
    // udiskie matches a cleartext device through its container, unlocked by then, so only a locked container matches.
    assert_eq!(
        rule_body(),
        "device_config:\n- is_crypto: true\n  is_unlocked: false\n  automount: false"
    );
    assert_eq!(text.lines().filter(|l| l.starts_with('#')).count(), 2);
}

#[test]
fn the_arguments_are_read_after_the_script_whatever_started_it() {
    let shebang = b"/usr/bin/python\0/usr/bin/udiskie\0--automount\0--no-notify\0--no-tray\0";
    assert_eq!(
        udiskie_args(shebang),
        Some(vec![
            "--automount".into(),
            "--no-notify".into(),
            "--no-tray".into()
        ])
    );
    assert_eq!(udiskie_args(b"udiskie\0"), Some(vec![]));
    assert_eq!(
        udiskie_args(b"/usr/bin/python\0/usr/bin/udiskie-mount\0-a\0"),
        None
    );
    assert_eq!(udiskie_args(b""), None);
    assert!(!names_config(&omarchy().args));
    assert!(!names_config(&[
        "--automount".to_string(),
        "--file-manager=flea".to_string()
    ]));
}

#[test]
fn the_config_folder_follows_the_processes_own_environment() {
    assert_eq!(
        config_of(b"HOME=/flea-test/home\0XDG_CONFIG_HOME=/flea-test/xdg\0"),
        Some(PathBuf::from("/flea-test/xdg/udiskie"))
    );
    // An empty XDG_CONFIG_HOME is unset, the reading userfile::config_home() takes.
    assert_eq!(
        config_of(b"XDG_CONFIG_HOME=\0HOME=/flea-test/home\0"),
        Some(PathBuf::from("/flea-test/home/.config/udiskie"))
    );
    assert_eq!(config_of(b"XDG_CONFIG_HOMEX=/nope\0PATH=/usr/bin\0"), None);
    assert_eq!(config_of(b""), None);
}

#[test]
fn the_helper_is_used_only_when_every_running_udiskie_reads_this_config() {
    let reader = omarchy();
    let elsewhere = Running {
        pid: 2,
        args: vec!["-c".into(), "/flea-test/udiskie.yml".into()],
        config: None,
    };
    assert!(!another_udiskie(&[reader.pid], &[omarchy()]));
    assert!(another_udiskie(&[reader.pid], &[omarchy(), elsewhere]));
}
