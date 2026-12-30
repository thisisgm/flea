//! The drive switch through the mounted Settings window: opening About, pressing the row, and a default run beside it.
use super::*;
use crate::{
    backend::Backend,
    g2::settings_pages::{claim::DESKTOP, Side},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{fs, path::Path, process::Stdio};

const MODULE: &str = "window::settings::claim::udiskie_shell_tests";

// Some(root) only in the child process the outer tests start in a marked folder of its own.
fn sandbox(case: &str) -> Option<PathBuf> {
    if std::env::var("ISSUE694_CASE").ok()? != case {
        return None;
    }
    let root = PathBuf::from(std::env::var_os("ISSUE694_ROOT").unwrap());
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    Some(root)
}

fn write_rule(root: &Path) {
    fs::create_dir_all(root.join("config/udiskie")).unwrap();
    fs::write(
        root.join("config/udiskie/config.yml"),
        flea::udiskierule::rule_text(),
    )
    .unwrap();
}

fn claimed() -> bool {
    flea::udiskierule::inspect().config == flea::udiskierule::Config::Flea
}

fn about(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
    cx.scheduler().allow_parking();
    let (backend, _requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|window, cx| {
        let mut shell = crate::state::tests::shell_with(backend, cx);
        shell.open_settings(window, cx);
        shell
    });
    shell.update_in(&mut cx, |shell, window, cx| {
        let panel = shell.settings.panel.clone().unwrap();
        panel.update(cx, |view, _| view.panel.show_section("about"));
        shell.settings.about_open = false;
        shell.ensure_settings_claim(window, cx);
    });
    cx.run_until_parked();
    (shell, cx)
}

fn drive(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Udiskie {
    shell.read_with(cx, |shell, _| shell.settings.claim.udiskie.clone())
}

// Enter on the drawn row, so the row's edit, the panel's request and the shell's dispatch all take part.
fn press(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| {
        let panel = shell.settings.panel.clone().unwrap();
        panel.update(cx, |view, cx| {
            view.panel.side = Side::Pane;
            view.panel.cursor = view
                .panel
                .rows
                .iter()
                .position(|row| row.id == "unlockEncryptedDrives")
                .unwrap();
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

#[gpui::test]
fn isolated_about_and_press(cx: &mut TestAppContext) {
    let Some(root) = sandbox("shell-press") else {
        return;
    };
    write_rule(&root);
    let (shell, mut cx) = about(cx);
    let read = drive(&shell, &mut cx);
    assert!(read.on(), "opening About reads the config");
    press(&shell, &mut cx);
    assert!(!claimed(), "the press released the rule");
    assert!(!drive(&shell, &mut cx).on());
    press(&shell, &mut cx);
    assert!(claimed(), "the next press claimed it again");
    let read = drive(&shell, &mut cx);
    assert!(read.on() && !read.running);
    assert_eq!(read.revision, 4, "each run starts and lands");
}

#[gpui::test]
fn isolated_overlap(cx: &mut TestAppContext) {
    if sandbox("shell-overlap").is_none() {
        return;
    }
    let (shell, mut cx) = about(cx);
    for want in [true, false] {
        shell.update_in(&mut cx, |shell, window, cx| {
            shell.settings.claim.packaged = true;
            shell.toggle_settings_claim(window, cx);
            shell.toggle_settings_udiskie(window, cx);
            assert!(shell.settings.claim.running && shell.settings.claim.udiskie.running);
        });
        cx.run_until_parked();
        assert_eq!(claimed(), want);
        let read = drive(&shell, &mut cx);
        assert_eq!((read.on(), read.running), (want, false));
        shell.read_with(&cx, |shell, _| {
            assert!(!shell.settings.claim.running);
            assert_eq!(shell.settings.claim.handler, DESKTOP);
        });
    }
    assert_eq!(drive(&shell, &mut cx).revision, 4);
}

#[gpui::test]
fn isolated_probe_during_a_default_run(cx: &mut TestAppContext) {
    let Some(root) = sandbox("shell-probe") else {
        return;
    };
    write_rule(&root);
    let (shell, mut cx) = about(cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.settings.claim.packaged = true;
        shell.settings.claim.udiskie = Udiskie::default();
        shell.toggle_settings_claim(window, cx);
        shell.settings.claim.udiskie.facts = Some(flea::udiskierule::inspect());
    });
    cx.run_until_parked();
    let read = drive(&shell, &mut cx);
    assert!(read.on(), "the facts read meanwhile survive the run");
}

#[gpui::test]
fn isolated_custom_config_and_reopen(cx: &mut TestAppContext) {
    let Some(root) = sandbox("shell-custom") else {
        return;
    };
    let mut running = Command::new(root.join("bin/udiskie"))
        .args(["-c", "/elsewhere.yml"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let (shell, mut cx) = about(cx);
    let read = drive(&shell, &mut cx);
    running.kill().unwrap();
    running.wait().unwrap();
    assert!(read.facts.unwrap().custom_config && read.inert());
    assert_eq!(
        read.rows()[1].label,
        Text::Key("settings.default.udiskie_owned")
    );
    // A second About drops an old failure and keeps a restart that is still owed.
    for (role, kept) in [(Role::Error, false), (Role::Foreground, true)] {
        shell.update_in(&mut cx, |shell, window, cx| {
            shell.settings.claim.udiskie.note = Some((Text::data("earlier"), role));
            shell.settings.about_open = false;
            shell.ensure_settings_claim(window, cx);
        });
        cx.run_until_parked();
        let read = drive(&shell, &mut cx);
        assert_eq!(read.note.is_some(), kept);
        assert!(!read.facts.unwrap().custom_config && !read.inert());
    }
}

fn reopen(shell: &mut Shell, window: &Window, cx: &mut Context<Shell>) {
    shell.settings.about_open = false;
    shell.ensure_settings_claim(window, cx);
}

// Facts no read in the sandbox returns, so any probe that lands shows.
fn landed() -> Udiskie {
    Udiskie {
        facts: Some(flea::udiskierule::Facts {
            installed: true,
            config: flea::udiskierule::Config::Flea,
            custom_config: true,
        }),
        note: Some((Text::data("udiskie did not come back"), Role::Error)),
        ..Udiskie::default()
    }
}

#[gpui::test]
fn isolated_late_probe(cx: &mut TestAppContext) {
    if sandbox("shell-late").is_none() {
        return;
    }
    let (shell, mut cx) = about(cx);
    // Nothing spawned runs before the park, so this read always finishes after the run landed.
    shell.update_in(&mut cx, |shell, window, cx| {
        reopen(shell, window, cx);
        shell.settings.claim.udiskie.land(landed());
    });
    cx.run_until_parked();
    let read = drive(&shell, &mut cx);
    assert_eq!((read.facts, read.note), (landed().facts, landed().note));
}

#[gpui::test]
fn isolated_reopen_while_running(cx: &mut TestAppContext) {
    if sandbox("shell-running").is_none() {
        return;
    }
    let (shell, mut cx) = about(cx);
    let running = Udiskie {
        running: true,
        ..landed()
    };
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.settings.claim.udiskie = running.clone();
        reopen(shell, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(drive(&shell, &mut cx), running, "no read landed on the run");
}

#[gpui::test]
fn isolated_failed_run_between_reopens(cx: &mut TestAppContext) {
    if sandbox("shell-unreturned").is_none() {
        return;
    }
    let (shell, mut cx) = about(cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        reopen(shell, window, cx);
        shell.toggle_settings_udiskie(window, cx);
        assert!(shell.settings.claim.udiskie.running);
        reopen(shell, window, cx);
    });
    cx.run_until_parked();
    let read = drive(&shell, &mut cx);
    assert!(claimed() && read.on() && !read.running);
    assert_eq!(read.note, landed().note);
    assert_eq!(read.revision, 2, "the run landed through land");
}

fn child(case: &str, test: &str) {
    udiskie_tests::run_child(case, &format!("{MODULE}::{test}"));
}

#[test]
fn about_reads_the_drive_facts_and_a_press_reaches_the_switch() {
    child("shell-press", "isolated_about_and_press");
}

#[test]
fn a_default_run_never_overwrites_a_drive_run_beside_it() {
    child("shell-overlap", "isolated_overlap");
}

#[test]
fn a_default_run_never_drops_the_drive_facts_read_meanwhile() {
    child("shell-probe", "isolated_probe_during_a_default_run");
}

#[test]
fn a_custom_udiskie_config_is_stated_when_about_opens() {
    child("shell-custom", "isolated_custom_config_and_reopen");
}

#[test]
fn a_read_that_finishes_after_a_drive_run_changes_nothing() {
    child("shell-late", "isolated_late_probe");
}

#[test]
fn reopening_about_during_a_drive_run_starts_no_read() {
    child("shell-running", "isolated_reopen_while_running");
}

#[test]
fn a_failed_drive_run_keeps_its_facts_and_note_across_reopens() {
    child("shell-unreturned", "isolated_failed_run_between_reopens");
}
