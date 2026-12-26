use super::*;
use crate::backend::fifotest::{mkfifo, within};
use crate::backend::testdir::TestDir;
use crate::udiskierule::{claim_in, release_in, rule_text};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

fn fresh(tag: &str) -> (TestDir, PathBuf) {
    let home = TestDir::new(tag);
    let dir = home.join("udiskie");
    (home, dir)
}

fn facts(installed: bool, config: Config) -> Facts {
    Facts {
        installed,
        config,
        custom_config: false,
    }
}

#[test]
fn a_fresh_folder_reads_as_off_and_installed() {
    let (_home, dir) = fresh("facts-off");
    assert_eq!(
        inspect_in(&dir, true, &[]),
        facts(true, Config::Absent)
    );
}

#[test]
fn a_claimed_config_reads_as_claimed_until_it_is_released() {
    let (_home, dir) = fresh("facts-claimed");
    claim_in(&dir).expect("claim");
    assert_eq!(
        inspect_in(&dir, true, &[]),
        facts(true, Config::Flea)
    );
    release_in(&dir).expect("release");
    assert_eq!(
        inspect_in(&dir, true, &[]),
        facts(true, Config::Absent)
    );
}

#[test]
fn a_user_config_in_either_file_reads_as_user_owned() {
    for name in ["config.yml", "config.json"] {
        let (_home, dir) = fresh("facts-owned");
        fs::create_dir_all(&dir).expect("folder");
        fs::write(dir.join(name), "program_options:\n  tray: true\n").expect("user config");
        assert_eq!(
            inspect_in(&dir, true, &[]),
            facts(true, Config::User),
            "{name}"
        );
    }
}

#[test]
fn a_flea_file_the_user_changed_reads_as_user_owned() {
    let (_home, dir) = fresh("facts-edited");
    fs::create_dir_all(&dir).expect("folder");
    fs::write(
        dir.join("config.yml"),
        format!("{}program_options:\n  tray: true\n", rule_text()),
    )
    .expect("edited config");
    assert_eq!(
        inspect_in(&dir, true, &[]),
        facts(true, Config::User)
    );
}

#[test]
fn a_box_without_udiskie_reads_as_absent() {
    let (_home, dir) = fresh("facts-absent");
    assert_eq!(
        inspect_in(&dir, false, &[]),
        facts(false, Config::Absent)
    );
}

// The release refuses a link, so a linked rule read as claimed would be a switch nobody can turn off.
#[test]
fn a_linked_config_is_the_users_whether_or_not_it_leads_anywhere() {
    for name in ["config.yml", "config.json"] {
        for target in [Some(rule_text()), None] {
            let (home, dir) = fresh("facts-link");
            fs::create_dir_all(&dir).expect("folder");
            let to = home.join("dotfiles.yml");
            if let Some(text) = &target {
                fs::write(&to, text).expect("target");
            }
            symlink(&to, dir.join(name)).expect("link");
            assert_eq!(
                inspect_in(&dir, true, &[]),
                facts(true, Config::User),
                "{name} {target:?}"
            );
            let claimed = claim_in(&dir).expect("a calm skip");
            assert!(
                matches!(&claimed, Outcome::Unchanged(line) if line.contains("so it was left alone")),
                "{name}: {claimed:?}"
            );
            assert_eq!(fs::read_link(dir.join(name)).expect("kept link"), to);
            assert_eq!(fs::read_dir(&dir).expect("folder").count(), 1);
            assert_eq!(to.exists(), target.is_some(), "nothing written through it");
        }
    }
}

#[test]
fn a_fifo_or_a_folder_in_the_configs_place_answers_at_once() {
    let (_home, dir) = fresh("facts-fifo");
    fs::create_dir_all(&dir).expect("folder");
    mkfifo(&dir.join("config.yml"));
    let at = dir.clone();
    assert_eq!(
        within("inspect_in", move || inspect_in(&at, true, &[])),
        facts(true, Config::User)
    );
    let at = dir.clone();
    assert!(within("claim_in", move || claim_in(&at)).is_err());

    let (_home, dir) = fresh("facts-folder");
    fs::create_dir_all(dir.join("config.yml")).expect("folder");
    assert_eq!(inspect_in(&dir, true, &[]), facts(true, Config::User));
}

#[test]
fn an_oversized_config_is_read_no_further_than_the_rule() {
    let (_home, dir) = fresh("facts-big");
    fs::create_dir_all(&dir).expect("folder");
    let path = dir.join("config.yml");
    fs::write(&path, rule_text()).expect("rule");
    // A sparse 64 GiB file: reading it whole would exhaust memory.
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .and_then(|file| file.set_len(64 << 30))
        .expect("grow");
    assert_eq!(held(&path).expect("read").len(), rule_text().len() + 1);
    assert_eq!(inspect_in(&dir, true, &[]), facts(true, Config::User));
}

#[test]
fn a_udiskie_started_on_another_config_is_told_apart() {
    let (_home, dir) = fresh("facts-custom");
    let started = |args: &[&str]| Running {
        pid: 1,
        args: args.iter().map(|arg| arg.to_string()).collect(),
        config: None,
    };
    for args in [&["-c", "/x.yml"][..], &["--config=/x.yml"], &["--no-config"]] {
        let read = inspect_in(&dir, true, &[started(args)]);
        assert!(read.custom_config && read.config == Config::Absent, "{args:?}: {read:?}");
    }
    assert!(!inspect_in(&dir, true, &[started(&["--automount"])]).custom_config);
}
