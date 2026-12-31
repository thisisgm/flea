use super::*;
use crate::backend::testdir::{removable, TestDir};
use std::os::unix::fs::MetadataExt;
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

const OMARCHY_SHAPE: &str = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nimage/png=imv.desktop\n\n[Added Associations]\ninode/directory=com.thisisgm.flea.desktop;\n";

const PACKAGED: &str =
    "[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/usr/lib/flea/flea-filemanager1\n";

// The trailing empty field separates invocations.
const RELOAD_ARGV: &[u8] =
    b"--user\0--timeout=2s\0call\0org.freedesktop.DBus\0/org/freedesktop/DBus\0org.freedesktop.DBus\0ReloadConfig\0\0";
const RELOAD_RETRY: &str =
    "busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig";

// Only the child receives the fixture environment, so parallel tests can keep using their own.
fn with_recording_busctl(test: &str, exit: u8, check: impl FnOnce(&Path, &Path)) {
    const CHILD: &str = "FLEA_DEFAULTS_RELOAD_TEST";
    if std::env::var(CHILD).as_deref() == Ok(test) {
        let root = std::env::current_dir().unwrap();
        assert!(removable(&root), "the child must run in a test sandbox");
        let service = root.join("data/dbus-1/services/org.freedesktop.FileManager1.service");
        assert_eq!(service_path().unwrap(), service);
        check(&service, &root.join("reloads"));
        return;
    }

    let dir = TestDir::new("defaults-reload");
    let system = dir.dir("system/dbus-1/services");
    fs::write(
        system.join("com.thisisgm.flea.FileManager1.service"),
        PACKAGED,
    )
    .unwrap();
    dir.file("reloads", "");
    dir.script(
        "busctl",
        &format!("#!/bin/sh\nprintf '%s\\000' \"$@\" '' >> reloads || exit 2\nexit {exit}\n"),
    );
    let inherited_path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        std::iter::once(dir.path().to_path_buf()).chain(std::env::split_paths(&inherited_path)),
    )
    .unwrap();
    let name = format!("defaults::tests::{test}");
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture"])
        .current_dir(dir.path())
        .env(CHILD, test)
        .env("PATH", path)
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=unused")
        .env("XDG_RUNTIME_DIR", dir.path())
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_DATA_DIRS", dir.join("system"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed;"),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn recording_busctl_reloads_on_claim_repeat_and_undo() {
    with_recording_busctl(
        "recording_busctl_reloads_on_claim_repeat_and_undo",
        0,
        |service, calls| {
            let claim = claim_service().unwrap();
            assert!(!claim.contains("ReloadConfig"), "{claim}");
            let held = fs::File::open(service).unwrap();
            let bytes = fs::read(service).unwrap();
            assert_eq!(fs::read(calls).unwrap(), RELOAD_ARGV, "first claim reload");

            held.set_modified(UNIX_EPOCH + Duration::from_secs(1_000_000_000))
                .unwrap();
            let before = held.metadata().unwrap();
            let repeat = claim_service().unwrap();
            assert!(!repeat.contains("ReloadConfig"), "{repeat}");
            assert_eq!(fs::read(service).unwrap(), bytes);
            let after = fs::metadata(service).unwrap();
            assert_eq!(after.modified().unwrap(), before.modified().unwrap());
            assert_eq!(after.ino(), before.ino());
            assert_eq!(
                fs::read(calls).unwrap(),
                RELOAD_ARGV.repeat(2),
                "repeat claim reload"
            );

            let undo = release_service().unwrap();
            assert!(!undo.contains("ReloadConfig"), "{undo}");
            assert!(!service.try_exists().unwrap());
            assert_eq!(
                fs::read(calls).unwrap(),
                RELOAD_ARGV.repeat(3),
                "undo reload"
            );
        },
    );
}

#[test]
fn recording_busctl_failure_keeps_claim_and_undo() {
    with_recording_busctl(
        "recording_busctl_failure_keeps_claim_and_undo",
        1,
        |service, calls| {
            let claim = claim_service().unwrap();
            assert!(fs::read_to_string(service).unwrap().starts_with(MARK));
            assert!(claim.contains(RELOAD_RETRY), "{claim}");
            assert_eq!(fs::read(calls).unwrap(), RELOAD_ARGV, "failed claim reload");

            let undo = release_service().unwrap();
            assert!(!service.try_exists().unwrap());
            assert!(undo.contains(RELOAD_RETRY), "{undo}");
            assert_eq!(
                fs::read(calls).unwrap(),
                RELOAD_ARGV.repeat(2),
                "failed undo reload"
            );
        },
    );
}

#[test]
fn the_first_desktop_list_naming_the_winner_shadows_the_plain_list() {
    let dir = crate::backend::testdir::TestDir::new("mime-shadow");
    let hyprland = dir.file(
        "hyprland-mimeapps.list",
        " [Default Applications] \r\ninode/directory=missing.desktop; folio.desktop ;\r\n",
    );
    let sway = dir.file(
        "sway-mimeapps.list",
        "[Default Applications]\ninode/directory=thunar.desktop\n",
    );
    assert_eq!(
        shadowing_mimeapps(dir.path(), "Sway:Missing::Hyprland", "folio.desktop"),
        Some(hyprland)
    );
    assert_eq!(
        shadowing_mimeapps(dir.path(), "Hyprland:Sway", "thunar.desktop"),
        Some(sway)
    );
}

#[test]
fn only_the_first_directory_default_in_the_exact_group_can_shadow() {
    let dir = crate::backend::testdir::TestDir::new("mime-no-shadow");
    dir.file("mimeapps.list", OMARCHY_SHAPE);
    dir.file("sway-mimeapps.list", OMARCHY_SHAPE);
    dir.dir("other-mimeapps.list");
    for text in [
        "[Default Applications]\ninode/directory=\ninode/directory=folio.desktop\n",
        "[Default Applications]\ninode/directory=;\n",
        "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\n",
        "[Default Applications]\ninode/directory=removed.desktop\n",
        "[Default Applications Extra]\ninode/directory=folio.desktop\n",
        "[Default Applications]\nimage/png=imv.desktop\n[Added Associations]\ninode/directory=folio.desktop;\n",
    ] {
        dir.file("hyprland-mimeapps.list", text);
        assert_eq!(shadowing_mimeapps(dir.path(), "Other:Hyprland", "folio.desktop"), None, "{text}");
    }
    assert_eq!(shadowing_mimeapps(dir.path(), "Sway", DESKTOP_ID), None);
    dir.file(
        "sway-mimeapps.list",
        "[Default Applications]\ninode/directory=;\n",
    );
    assert_eq!(shadowing_mimeapps(dir.path(), "Sway", ""), None);
    assert_eq!(shadowing_mimeapps(dir.path(), "", "folio.desktop"), None);
}

// ui/js/MakeDefault.js finished() reads these statuses, so a sentence can change without the row losing its state.
#[test]
fn a_build_with_no_desktop_entry_exits_with_its_own_status() {
    assert_eq!(claim_from(None), EXIT_UNINSTALLED);
    assert!(![0, REFUSED, 2, EXIT_XDG_MIME].contains(&EXIT_UNINSTALLED), "usage is 2 and any other refusal is 1");
}

#[test]
fn an_xdg_mime_that_could_not_run_or_finish_exits_with_its_own_status() {
    let finished = exited(&["default", DESKTOP_ID, MIME], Some(3));
    assert_eq!(finished.text, "xdg-mime default com.thisisgm.flea.desktop inode/directory could not finish (exit status 3)");
    assert_eq!(finished.status, EXIT_XDG_MIME);
    let missing = missing_xdg_mime();
    assert_eq!(missing.text, "xdg-mime is not installed. Install xdg-utils.");
    assert_eq!(missing.status, EXIT_XDG_MIME);
    assert_ne!(EXIT_XDG_MIME, EXIT_UNINSTALLED);
}

#[test]
fn the_first_refusal_picks_the_exit_status_and_a_clean_run_exits_zero() {
    let xdg = || Refusal {
        text: "xdg-mime".to_string(),
        status: EXIT_XDG_MIME,
    };
    fn ok<E>(s: &str) -> Result<String, E> {
        Ok(s.to_string())
    }
    assert_eq!(
        report(
            Err(xdg()),
            [ok("a"), Err("keys".to_string()), ok("u"), ok("dock"), ok("icons")]
        ),
        EXIT_XDG_MIME
    );
    assert_eq!(
        report(
            ok("a"),
            [Err("reveal".to_string()), Err("keys".to_string()), ok("u"), ok("dock"), ok("icons")]
        ),
        REFUSED
    );
    assert_eq!(
        report(
            ok("a"),
            [ok("b"), ok("c"), Err("udiskie".to_string()), ok("dock"), ok("icons")]
        ),
        REFUSED
    );
    assert_eq!(
        report(
            ok("a"),
            [ok("b"), ok("c"), ok("d"), Err("dock".to_string()), ok("icons")]
        ),
        REFUSED
    );
    assert_eq!(
        report(
            ok("a"),
            [ok("b"), ok("c"), ok("d"), ok("dock"), Err("icons".to_string())]
        ),
        REFUSED
    );
    assert_eq!(report(ok("a"), [ok("b"), ok("c"), ok("d"), ok("dock"), ok("icons")]), 0);
}

#[test]
fn a_registration_that_cannot_be_read_says_why_in_words() {
    let dir = crate::backend::testdir::TestDir::new("defaultsunreadable");
    let folder = dir.dir("registration.service");
    assert_eq!(packaged_exec(&folder).unwrap_err(), format!("{} could not be read: item is a folder", folder.display()));
}

#[test]
fn the_exec_is_copied_from_the_packaged_registration_and_never_written_down_here() {
    assert_eq!(exec_line(PACKAGED), Some("/usr/lib/flea/flea-filemanager1"));
    // A registration this cannot read an Exec out of is refused rather than guessed at.
    assert_eq!(exec_line("[D-BUS Service]\nName=org.freedesktop.FileManager1\n"), None);
    assert_eq!(exec_line("[D-BUS Service]\nExec=\n"), None);
    assert_eq!(exec_line(""), None);
}

#[test]
fn the_written_file_leads_with_its_provenance_and_carries_the_packaged_exec() {
    let text = service_text(exec_line(PACKAGED).expect("the packaged Exec"));
    assert_eq!(
        text,
        "# Written by `flea --default`; `flea --default off` removes it.\n[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/usr/lib/flea/flea-filemanager1\n"
    );
    // The first line is what tells Flea's file from somebody else's, so release reads it too.
    assert!(text.starts_with(MARK));
    assert!(!PACKAGED.starts_with(MARK));
}

#[test]
fn drop_default_removes_only_fleas_line_in_the_default_section() {
    let out = drop_default(OMARCHY_SHAPE, MIME, DESKTOP_ID).expect("the file names Flea");
    assert_eq!(out, "[Default Applications]\nimage/png=imv.desktop\n\n[Added Associations]\ninode/directory=com.thisisgm.flea.desktop;\n");
}

#[test]
fn drop_default_leaves_a_file_that_does_not_name_flea_alone() {
    assert_eq!(drop_default("[Default Applications]\ninode/directory=thunar.desktop\n", MIME, DESKTOP_ID), None);
    assert_eq!(drop_default("inode/directory=com.thisisgm.flea.desktop\n", MIME, DESKTOP_ID), None);
    assert_eq!(drop_default("", MIME, DESKTOP_ID), None);
}

#[test]
fn drop_default_keeps_the_rest_of_a_list_value() {
    // gio writes a trailing semicolon where xdg-mime writes none; both are one claim.
    assert_eq!(
        drop_default(
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;\n",
            MIME,
            DESKTOP_ID
        ),
        Some("[Default Applications]\n".to_string())
    );
    assert_eq!(
        drop_default(
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;thunar.desktop;\n",
            MIME,
            DESKTOP_ID
        ),
        Some("[Default Applications]\ninode/directory=thunar.desktop\n".to_string())
    );
}

#[test]
fn drop_default_keeps_a_last_line_with_no_newline_intact() {
    let out = drop_default(
        "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nimage/png=imv.desktop",
        MIME,
        DESKTOP_ID,
    );
    assert_eq!(
        out,
        Some("[Default Applications]\nimage/png=imv.desktop".to_string())
    );
}

#[test]
fn trash_scheme_handler_shadowing_and_drop_match_directory_rules() {
    let dir = crate::backend::testdir::TestDir::new("trash-mime-shadow");
    let hyprland = dir.file(
        "hyprland-mimeapps.list",
        "[Default Applications]\nx-scheme-handler/trash=folio.desktop;\n",
    );
    assert_eq!(
        shadowing_mimeapps_for(dir.path(), "Hyprland", TRASH_MIME, "folio.desktop"),
        Some(hyprland)
    );
    assert_eq!(
        shadowing_mimeapps_for(dir.path(), "Hyprland", MIME, "folio.desktop"),
        None
    );
    assert_eq!(
        drop_default(
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop;folio.desktop;\n",
            TRASH_MIME,
            DESKTOP_ID,
        ),
        Some(
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=folio.desktop\n"
                .to_string()
        )
    );
}

#[test]
fn user_handlers_and_prepend_default_preserve_ordered_lists_and_release_detects_desktop_flea() {
    let text = "[Default Applications]\ninode/directory=chosen.desktop;backup.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;backup.desktop;\nimage/png=imv.desktop\n\n[Added Associations]\nx-scheme-handler/trash=other.desktop;\n";
    assert_eq!(
        user_handlers(text, MIME, DESKTOP_ID),
        vec!["chosen.desktop", "backup.desktop"]
    );
    assert_eq!(
        user_handlers(text, TRASH_MIME, DESKTOP_ID),
        vec!["chosen.desktop", "backup.desktop"]
    );
    let after_xdg = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nimage/png=imv.desktop\n";
    let prepended = prepend_default(
        after_xdg,
        MIME,
        DESKTOP_ID,
        &["chosen.desktop".into(), "backup.desktop".into()],
    );
    assert_eq!(
        prepended,
        "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;chosen.desktop;backup.desktop;\nimage/png=imv.desktop\n"
    );
    assert_eq!(
        drop_default(&prepended, MIME, DESKTOP_ID),
        Some("[Default Applications]\ninode/directory=chosen.desktop;backup.desktop\nimage/png=imv.desktop\n".to_string())
    );
    let dir = crate::backend::testdir::TestDir::new("release-desktop-shadow");
    let hypr = dir.file(
        "hyprland-mimeapps.list",
        "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop;\n",
    );
    assert_eq!(
        desktop_mimeapps_for(dir.path(), "Hyprland", TRASH_MIME, DESKTOP_ID),
        Some(hypr)
    );
}

#[test]
fn user_handlers_deduplicates_many_distinct_ids_in_order() {
    let ids: Vec<String> = (0..5_000).map(|i| format!("h{i}.desktop")).collect();
    let list = format!(
        "[Default Applications]\n{TRASH_MIME}={DESKTOP_ID};{};h0.desktop;h4999.desktop;\n",
        ids.join(";")
    );
    let got = user_handlers(&list, TRASH_MIME, DESKTOP_ID);
    assert_eq!(got, ids);
}
