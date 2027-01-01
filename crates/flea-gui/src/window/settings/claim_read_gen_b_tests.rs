//! Reopen-during-portal-restart, desktop-entry removal, hung-pacman decoupling, and gate cleanup tests.
use super::read_gen_tests::{
    make_default_row, open_about_window, reopen_about, run_child_in, sandbox, script, wait_until,
    WAIT_GATE_SH,
};
use flea::ui_logic_settings_pages::{rows::Role, Text};
use flea::update_local::workdir::{make_tree, WorkDir};
use gpui::TestAppContext;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MODULE: &str = "window::settings::claim::read_gen_b_tests";

fn process_alive(pid: &str) -> bool {
    fs::read_to_string(Path::new("/proc").join(pid.trim()).join("status"))
        .is_ok_and(|status| !status.lines().any(|line| line.starts_with("State:\tZ")))
}

#[gpui::test]
fn isolated_reopen_during_portal_restart(cx: &mut TestAppContext) {
    let Some((root, _guard)) = sandbox("portal-reopen") else {
        return;
    };
    let (shell, mut cx) = open_about_window(cx);
    wait_until(&mut cx, "initial settled", |cx| {
        make_default_row(&shell, cx) == (false, false)
    });

    // Gate systemctl try-restart and watch the parallel post-action dock probe finish [Flea, chrome].
    fs::write(root.join("gate-next-systemctl"), "").unwrap();
    fs::write(root.join("watch-post-action-dock"), "").unwrap();
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
    });
    wait_until(
        &mut cx,
        "systemctl entered and post-action dock done",
        |_| root.join("systemctl-entered").exists() && root.join("post-action-dock-done").exists(),
    );

    // Externally re-add folio AFTER the action's post-probe finished, then reopen About.
    fs::write(root.join("dock.pins"), "folio\nchrome\ncom.thisisgm.flea\n").unwrap();
    reopen_about(&shell, &mut cx);
    assert!(
        make_default_row(&shell, &mut cx).1,
        "row must stay inert while action is still running"
    );

    // Release systemctl; land() must trigger one fresh read that sees folio and keeps switch OFF.
    fs::write(root.join("systemctl-release"), "").unwrap();
    wait_until(&mut cx, "fresh read settled after portal restart", |cx| {
        shell.read_with(cx, |s, _| {
            !s.settings.claim.running && !s.settings.claim.read_pending()
        })
    });
    assert_eq!(
        make_default_row(&shell, &mut cx),
        (false, false),
        "switch must reflect external folio addition, not stale action snapshot"
    );
    assert!(shell.read_with(&cx, |s, _| s.settings.claim.dock_default_unclaimed));

    // Next click must repair (--default --no-udiskie), NOT release (--default off --no-udiskie).
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
    });
    wait_until(&mut cx, "second repair finished", |cx| {
        shell.read_with(cx, |s, _| {
            !s.settings.claim.running && s.settings.claim.claimed()
        })
    });
    assert_eq!(
        fs::read_to_string(root.join("flea.args")).unwrap(),
        "--default\n--no-udiskie\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("flea.history")).unwrap(),
        "--default --no-udiskie\n--default --no-udiskie\n"
    );
    assert_eq!(make_default_row(&shell, &mut cx), (true, false));
}

#[gpui::test]
fn isolated_desktop_entry_removed_during_action(cx: &mut TestAppContext) {
    let Some((root, _guard)) = sandbox("desktop-removed-reopen") else {
        return;
    };
    let (shell, mut cx) = open_about_window(cx);
    wait_until(&mut cx, "initial settled", |cx| {
        make_default_row(&shell, cx) == (false, false)
    });

    fs::write(root.join("gate-next-systemctl"), "").unwrap();
    fs::write(root.join("watch-post-action-dock"), "").unwrap();
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
    });
    wait_until(
        &mut cx,
        "systemctl entered and post-action dock done",
        |_| root.join("systemctl-entered").exists() && root.join("post-action-dock-done").exists(),
    );

    // Remove the packaged desktop entry while the action is still finishing, then reopen About.
    fs::remove_file(root.join("data/applications/com.thisisgm.flea.desktop")).unwrap();
    reopen_about(&shell, &mut cx);
    fs::write(root.join("systemctl-release"), "").unwrap();

    wait_until(&mut cx, "fresh read cleared pending", |cx| {
        shell.read_with(cx, |s, _| {
            !s.settings.claim.running && !s.settings.claim.read_pending()
        })
    });
    shell.read_with(&cx, |s, _| {
        assert!(
            !s.settings.claim.packaged,
            "fresh read must detect removed desktop entry"
        );
        assert!(
            s.settings.claim.inert(),
            "switch must stay disabled when desktop entry is gone"
        );
    });
    assert!(make_default_row(&shell, &mut cx).1);

    // Clicking must do nothing (no second CLI invocation).
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
        assert!(!shell.settings.claim.running);
    });
    assert_eq!(
        fs::read_to_string(root.join("flea.history")).unwrap(),
        "--default --no-udiskie\n"
    );
}

#[gpui::test]
fn isolated_desktop_entry_removed_without_reopen(cx: &mut TestAppContext) {
    let Some((root, _guard)) = sandbox("desktop-removed-same-open") else {
        return;
    };
    let (shell, mut cx) = open_about_window(cx);
    wait_until(&mut cx, "initial settled", |cx| {
        make_default_row(&shell, cx) == (false, false)
    });

    fs::write(root.join("gate-next-systemctl"), "").unwrap();
    fs::write(root.join("watch-post-action-dock"), "").unwrap();
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
    });
    wait_until(
        &mut cx,
        "systemctl entered and post-action dock done",
        |_| root.join("systemctl-entered").exists() && root.join("post-action-dock-done").exists(),
    );

    // Remove the desktop entry while systemctl is held and release WITHOUT reopening About.
    fs::remove_file(root.join("data/applications/com.thisisgm.flea.desktop")).unwrap();
    fs::write(root.join("fail-systemctl"), "").unwrap();
    fs::write(root.join("systemctl-release"), "").unwrap();

    wait_until(&mut cx, "action completed with entry rechecked", |cx| {
        shell.read_with(cx, |s, _| {
            !s.settings.claim.running && !s.settings.claim.read_pending()
        })
    });
    shell.read_with(&cx, |s, _| {
        assert!(!s.settings.claim.packaged, "must recheck desktop entry");
        assert!(s.settings.claim.inert(), "switch must settle disabled");
        assert_eq!(
            s.settings.claim.note,
            Some((Text::Key("settings.default.portal"), Role::Foreground)),
            "action status note must be preserved"
        );
    });
    assert!(make_default_row(&shell, &mut cx).1);

    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
        assert!(!shell.settings.claim.running);
    });
    assert_eq!(
        fs::read_to_string(root.join("flea.history")).unwrap(),
        "--default --no-udiskie\n"
    );
}

#[gpui::test]
fn isolated_hung_pacman_does_not_block_switch(cx: &mut TestAppContext) {
    let Some((root, _guard)) = sandbox("hung-pacman") else {
        return;
    };
    let (shell, mut cx) = open_about_window(cx);
    wait_until(&mut cx, "pacman entered", |_| {
        root.join("pacman-entered").exists()
    });
    let pacman_pid = fs::read_to_string(root.join("pacman.pid")).unwrap();
    // Even while pacman -Qqo is still held, makeDefault must settle and become interactive.
    wait_until(&mut cx, "switch settled while pacman held", |cx| {
        make_default_row(&shell, cx) == (false, false)
    });
    assert!(
        !root.join("pacman-release").exists() && process_alive(&pacman_pid),
        "held pacman must still be alive when the default switch settles"
    );

    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
    });
    wait_until(&mut cx, "repair completed while pacman held", |cx| {
        shell.read_with(cx, |s, _| {
            !s.settings.claim.running && s.settings.claim.claimed()
        })
    });
    assert_eq!(
        fs::read_to_string(root.join("flea.args")).unwrap(),
        "--default\n--no-udiskie\n"
    );
    assert_eq!(make_default_row(&shell, &mut cx), (true, false));
}

#[gpui::test]
fn isolated_reopen_during_running_claim(cx: &mut TestAppContext) {
    let Some((root, _guard)) = sandbox("running-reopen") else {
        return;
    };
    let (shell, mut cx) = open_about_window(cx);
    wait_until(&mut cx, "initial settled", |cx| {
        shell.read_with(cx, |s, _| !s.settings.claim.read_pending())
    });
    assert_eq!(make_default_row(&shell, &mut cx), (false, false));

    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
    });
    wait_until(&mut cx, "flea started", |_| {
        root.join("flea-started").exists()
    });
    let (rev_before, gen_before) = shell.read_with(&cx, |s, _| {
        (s.settings.claim.revision, s.settings.claim.read_generation)
    });
    reopen_about(&shell, &mut cx);
    shell.read_with(&cx, |s, _| {
        assert_eq!(s.settings.claim.revision, rev_before);
        assert!(s.settings.claim.read_generation > gen_before);
        assert!(s.settings.claim.running);
    });
    fs::write(root.join("flea-release"), "").unwrap();
    wait_until(
        &mut cx,
        "running claim landed and fresh read settled",
        |cx| {
            shell.read_with(cx, |s, _| {
                !s.settings.claim.running
                    && !s.settings.claim.read_pending()
                    && s.settings.claim.claimed()
            })
        },
    );
    assert_eq!(
        fs::read_to_string(root.join("flea.args")).unwrap(),
        "--default\n--no-udiskie\n"
    );
    assert_eq!(make_default_row(&shell, &mut cx), (true, false));
}

#[test]
fn reopen_during_running_claim_still_delivers_action_completion() {
    run_child_in(
        MODULE,
        "running-reopen",
        "isolated_reopen_during_running_claim",
    );
}

#[test]
fn reopen_during_portal_restart_triggers_fresh_read_and_next_click_repairs() {
    run_child_in(
        MODULE,
        "portal-reopen",
        "isolated_reopen_during_portal_restart",
    );
}

#[test]
fn reopen_after_desktop_entry_removed_during_action_disables_switch() {
    run_child_in(
        MODULE,
        "desktop-removed-reopen",
        "isolated_desktop_entry_removed_during_action",
    );
}

#[test]
fn desktop_entry_removed_during_action_without_reopen_disables_switch() {
    run_child_in(
        MODULE,
        "desktop-removed-same-open",
        "isolated_desktop_entry_removed_without_reopen",
    );
}

#[test]
fn hung_pacman_does_not_block_default_switch_settle_or_click() {
    run_child_in(
        MODULE,
        "hung-pacman",
        "isolated_hung_pacman_does_not_block_switch",
    );
}

#[test]
fn gate_helper_exits_promptly_when_sandbox_disappears() {
    let parent = WorkDir::new(Path::new("/tmp")).unwrap();
    assert!(parent.path().is_absolute() && parent.marker().is_file());
    let pid_file = parent.path().join("gate.pid");
    let tmp_pid = parent.path().join("gate.pid.tmp");
    let sandbox_dir = parent.path().join("sandbox");
    let sandbox_marker = sandbox_dir.join(".flea-test-sandbox");
    make_tree(&sandbox_dir.join("bin"), 0o700).unwrap();
    fs::write(&sandbox_marker, "gate cleanup test\n").unwrap();
    script(
        &sandbox_dir,
        "gate-helper",
        &format!(
            "{WAIT_GATE_SH}\nprintf '%s\\n' \"$$\" > '{}' && /bin/mv '{}' '{}'\nwait_gate \"$READGEN_ROOT/never-created\"\nexit 0",
            tmp_pid.display(),
            tmp_pid.display(),
            pid_file.display()
        ),
    );
    let mut child = Command::new(sandbox_dir.join("bin/gate-helper"))
        .env("READGEN_ROOT", &sandbox_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let ready = Instant::now();
    while !pid_file.exists() {
        assert!(ready.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    let pid = fs::read_to_string(&pid_file).unwrap();
    assert!(sandbox_dir.starts_with(parent.path()) && sandbox_marker.is_file());
    // Simulate a panicked test removing only the verified child sandbox directory.
    fs::remove_dir_all(&sandbox_dir).unwrap();
    let exit_start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if exit_start.elapsed() >= Duration::from_secs(2) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("gate helper did not exit promptly after sandbox disappeared");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success(), "gate helper failed: {status}");
    assert!(
        !Path::new("/proc").join(pid.trim()).exists(),
        "gate helper leaked after sandbox disappeared"
    );
}
