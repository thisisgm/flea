use super::*;

const OMARCHY_SHAPE: &str = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nimage/png=imv.desktop\n\n[Added Associations]\ninode/directory=com.thisisgm.flea.desktop;\n";

const PACKAGED: &str =
    "[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/usr/lib/flea/flea-filemanager1\n";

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
    let xdg = || Refusal { text: "xdg-mime".to_string(), status: EXIT_XDG_MIME };
    fn ok<E>(s: &str) -> Result<String, E> {
        Ok(s.to_string())
    }
    assert_eq!(report(Err(xdg()), [ok("a"), Err("keys".to_string()), ok("u")]), EXIT_XDG_MIME);
    assert_eq!(report(ok("a"), [Err("reveal".to_string()), Err("keys".to_string()), ok("u")]), REFUSED);
    assert_eq!(report(ok("a"), [ok("b"), ok("c"), Err("udiskie".to_string())]), REFUSED);
    assert_eq!(report(ok("a"), [ok("b"), ok("c"), ok("d")]), 0);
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
