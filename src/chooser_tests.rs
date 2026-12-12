use super::*;
use crate::backend::testdir::TestDir;
use std::fs;

const BOX_SHAPE: &str = "[preferred]\ndefault=hyprland;gtk\n";
const FOLIO_OMARCHY: &str = "[preferred]\ndefault=hyprland;gtk\norg.freedesktop.impl.portal.FileChooser=folio;gtk\norg.freedesktop.impl.portal.Secret=gnome-keyring\n";
const CLAIMED_FOLIO: &str = "[preferred]\ndefault=hyprland;gtk\n# flea replaced: org.freedesktop.impl.portal.FileChooser=folio;gtk\norg.freedesktop.impl.portal.FileChooser=flea;gtk\norg.freedesktop.impl.portal.Secret=gnome-keyring\n";

#[test]
fn omarchy_folio_routing_is_restored_byte_for_byte() {
    let claimed = set_preferred(FOLIO_OMARCHY, IFACE, PREFERRED).expect("the Folio route changes");
    assert_eq!(claimed, CLAIMED_FOLIO);
    assert_eq!(set_preferred(&claimed, IFACE, PREFERRED), None);
    assert_eq!(
        drop_preferred(&claimed, IFACE).as_deref(),
        Some(FOLIO_OMARCHY)
    );
}

#[test]
fn off_restores_folio_in_the_desktop_file_and_removes_the_old_flea_file() {
    let dir = TestDir::new("chooser-folio-upgrade");
    let desktop = dir.file("hyprland-portals.conf", FOLIO_OMARCHY);
    let old_flea = "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n";
    let plain = dir.file("portals.conf", old_flea);
    claim_chooser((desktop.clone(), true, None), PREFERRED).expect("claim effective desktop file");
    assert_eq!(
        fs::read_to_string(&desktop).expect("read claimed route"),
        CLAIMED_FOLIO
    );
    assert_eq!(
        fs::read_to_string(&plain).expect("read hidden route"),
        old_flea
    );
    release_chooser(dir.path()).expect("undo chooser claim");
    assert_eq!(
        fs::read_to_string(&desktop).expect("read restored route"),
        FOLIO_OMARCHY
    );
    assert!(!plain.exists());
}

#[test]
fn set_preferred_adds_the_key_without_touching_the_default() {
    let out = set_preferred(BOX_SHAPE, IFACE, PREFERRED).expect("the file gains a line");
    assert_eq!(out, "[preferred]\ndefault=hyprland;gtk\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n");
}

#[test]
fn set_preferred_creates_the_group_when_the_file_has_another_one() {
    let out = set_preferred("[something]\nkey=value\n", IFACE, PREFERRED).expect("the file gains a group");
    assert_eq!(out, "[something]\nkey=value\n[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n");
}

#[test]
fn set_preferred_replaces_another_backend_and_answers_none_for_its_own() {
    let held = "[preferred]\norg.freedesktop.impl.portal.FileChooser=gtk\ndefault=hyprland\n";
    let out = set_preferred(held, IFACE, PREFERRED).expect("the value changes");
    assert_eq!(
        out,
        "[preferred]\n# flea replaced: org.freedesktop.impl.portal.FileChooser=gtk\norg.freedesktop.impl.portal.FileChooser=flea;gtk\ndefault=hyprland\n"
    );
    assert_eq!(set_preferred(&out, IFACE, PREFERRED), None);
}

// The reported box: a desktop file routing the chooser to Nautilus, which the claim now edits in place.
const NAUTILUS: &str = "[preferred]\ndefault=hyprland;gtk\norg.freedesktop.impl.portal.FileChooser=gnome;gtk\n";

#[test]
fn a_claim_and_its_undo_put_the_replaced_backend_back_byte_for_byte() {
    let claimed = set_preferred(NAUTILUS, IFACE, PREFERRED).expect("the value changes");
    assert_eq!(preferred_value(&claimed, IFACE).as_deref(), Some(PREFERRED));
    assert_eq!(drop_preferred(&claimed, IFACE).as_deref(), Some(NAUTILUS));
}

#[test]
fn a_second_claim_after_a_hand_edit_keeps_one_note_naming_the_latest_backend() {
    let claimed = set_preferred(NAUTILUS, IFACE, PREFERRED).expect("claimed");
    let edited = claimed.replace("FileChooser=flea;gtk", "FileChooser=kde");
    let again = set_preferred(&edited, IFACE, PREFERRED).expect("claimed again");
    assert_eq!(again.matches(REPLACED).count(), 1, "one note, not two: {:?}", again);
    assert!(again.contains("# flea replaced: org.freedesktop.impl.portal.FileChooser=kde\n"));
    assert_eq!(drop_preferred(&again, IFACE).as_deref(), Some(edited.replace("# flea replaced: org.freedesktop.impl.portal.FileChooser=gnome;gtk\n", "").as_str()));
}

#[test]
fn an_undo_leaves_a_backend_the_user_chose_after_the_claim_alone() {
    let claimed = set_preferred(NAUTILUS, IFACE, PREFERRED).expect("claimed");
    let edited = claimed.replace("FileChooser=flea;gtk", "FileChooser=kde");
    assert_eq!(drop_preferred(&edited, IFACE), None);
}

#[test]
fn a_bare_flea_value_is_flea_s_own_and_never_saved_as_the_one_to_restore() {
    let bare = "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea\n";
    let out = set_preferred(bare, IFACE, PREFERRED).expect("the value changes");
    assert!(!out.contains(REPLACED), "{:?}", out);
    assert_eq!(drop_preferred(&out, IFACE).as_deref(), Some("[preferred]\n"));
}

#[test]
fn set_preferred_puts_the_key_inside_the_group_and_not_after_the_next_one() {
    let two = "[preferred]\ndefault=hyprland\n\n[other]\nkey=value\n";
    let out = set_preferred(two, IFACE, PREFERRED).expect("the file gains a line");
    assert_eq!(out, "[preferred]\ndefault=hyprland\n\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n[other]\nkey=value\n");
}

#[test]
fn drop_preferred_removes_only_fleas_line() {
    let held = "[preferred]\ndefault=hyprland;gtk\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n";
    assert_eq!(drop_preferred(held, IFACE), Some("[preferred]\ndefault=hyprland;gtk\n".to_string()));
    assert_eq!(drop_preferred(BOX_SHAPE, IFACE), None);
    assert_eq!(drop_preferred("", IFACE), None);
}

#[test]
fn a_terminal_run_restarts_the_portal_and_a_piped_one_leaves_it_to_its_caller() {
    let calls = std::cell::Cell::new(0);
    let restart = |ok: bool| {
        let calls = &calls;
        move |_: &Path| {
            calls.set(calls.get() + 1);
            ok
        }
    };
    let systemctl = Some(Path::new("/fixture/systemctl"));
    assert_eq!(follow_line(true, None, restart(true)), SESSION_RESTART);
    assert_eq!(follow_line(false, None, restart(true)), SESSION_RESTART);
    assert_eq!(
        follow_line(false, systemctl, restart(true)),
        AT_STARTUP,
        "a piped run is told how to restart"
    );
    assert_eq!(calls.get(), 0, "a piped run never restarts the portal");
    assert_eq!(follow_line(true, systemctl, restart(true)), RESTARTED);
    assert_eq!(
        follow_line(true, systemctl, restart(false)),
        AT_STARTUP,
        "a refused restart falls back to the command"
    );
    assert_eq!(calls.get(), 2, "a terminal run restarts exactly once");
}

#[test]
fn drop_preferred_leaves_the_same_key_in_another_group_alone() {
    let elsewhere = "[other]\norg.freedesktop.impl.portal.FileChooser=gtk\n";
    assert_eq!(drop_preferred(elsewhere, IFACE), None);
}

#[test]
fn a_flea_spelled_value_keeps_the_note_naming_the_backend_before_it() {
    let noted = "[preferred]\n# flea replaced: org.freedesktop.impl.portal.FileChooser=gnome;gtk\norg.freedesktop.impl.portal.FileChooser=flea\n";
    let out = set_preferred(noted, IFACE, PREFERRED).expect("the value changes");
    assert!(out.contains("# flea replaced: org.freedesktop.impl.portal.FileChooser=gnome;gtk\n"), "{:?}", out);
    assert_eq!(drop_preferred(&out, IFACE).as_deref(), Some("[preferred]\norg.freedesktop.impl.portal.FileChooser=gnome;gtk\n"));
}

#[test]
fn an_undo_never_deletes_a_desktop_file_it_leaves_empty_but_does_delete_its_own() {
    let d = TestDir::new("chooser-release");
    let only_flea = "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n";
    let desktop = d.file("hyprland-portals.conf", only_flea);
    let line = release_file(&desktop, false).expect("released").expect("a line");
    assert!(line.contains("Flea's line removed"), "{}", line);
    assert_eq!(fs::read_to_string(&desktop).expect("the user's file stays"), "[preferred]\n");
    let plain = d.file("portals.conf", only_flea);
    release_file(&plain, true).expect("released").expect("a line");
    assert!(!plain.exists(), "Flea's own portals.conf goes when its line was all it held");
}

#[test]
fn a_note_left_without_its_line_is_dropped_so_an_undo_restores_nothing_it_names() {
    let stale = "[preferred]\n# flea replaced: org.freedesktop.impl.portal.FileChooser=gnome;gtk\ndefault=hyprland;gtk\n";
    let out = set_preferred(stale, IFACE, PREFERRED).expect("the file gains a line");
    assert!(!out.contains(REPLACED), "{:?}", out);
    assert_eq!(drop_preferred(&out, IFACE).as_deref(), Some("[preferred]\ndefault=hyprland;gtk\n"));
}

#[test]
fn a_portal_file_that_cannot_be_read_says_why_in_words() {
    let dir = TestDir::new("chooserunreadable");
    // A folder where the file belongs: reading it is refused with a reason a person can act on.
    let folder = dir.dir("portals.conf");
    let expected = format!("{} could not be read: item is a folder", folder.display());
    assert_eq!(
        claim_chooser((folder.clone(), false, None), PREFERRED).unwrap_err(),
        expected
    );
    assert_eq!(release_file(&folder, true).unwrap_err(), expected);
}

// The rerun it asks for is the command the user ran: --picker alone must not be told to make Flea the default for everything.
#[test]
fn an_unknown_desktop_asks_for_the_command_the_user_ran() {
    let found = vec![PathBuf::from("/h/hyprland-portals.conf"), PathBuf::from("/h/sway-portals.conf")];
    for command in ["flea --picker", "flea --default"] {
        let asked = unknown_desktop(&found, command);
        assert!(asked.contains("reads /h/hyprland-portals.conf or /h/sway-portals.conf. "), "{}", asked);
        assert!(asked.ends_with(&format!("Run {} inside the desktop session.", command)), "{}", asked);
    }
    let claims = include_str!("claims.rs");
    assert_eq!(claims.matches("chooser::claim(\"flea --picker\")").count(), 1, "the picker route names itself");
    assert_eq!(claims.matches("chooser::claim(\"flea --default\")").count(), 1, "the default route names itself");
}

#[test]
fn desktop_fallbacks_change_only_the_chooser_and_survive_a_reclaim() {
    for (desktop, chain) in [
        ("KDE", "flea;kde;gtk"),
        ("ubuntu:GNOME", "flea;gnome;gtk"),
        ("GNOME-Classic:gnome", "flea;gnome;gtk"),
        ("Hyprland", "flea;gtk"),
        ("sway", "flea;gtk"),
        ("", "flea;gtk"),
    ] {
        assert_eq!(preferred_for(desktop), chain);
        let dir = TestDir::new("chooser-desktop-route");
        let path = dir.path().join("portals.conf");
        claim_chooser((path.clone(), false, None), preferred_for(desktop)).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{GROUP}\n{IFACE}={chain}\n")
        );

        fs::write(&path, FOLIO_OMARCHY).unwrap();
        claim_chooser((path.clone(), false, None), PREFERRED).unwrap();
        claim_chooser((path.clone(), false, None), chain).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            CLAIMED_FOLIO.replace("=flea;gtk", &format!("={chain}"))
        );
        release_chooser(dir.path()).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), FOLIO_OMARCHY);
    }
}

#[test]
fn a_new_override_preserves_lower_priority_interfaces_and_yields_to_future_vendor_changes() {
    let dir = TestDir::new("chooser-inheritance");
    let vendor = dir.dir("vendor");
    let location = vendor.join("xdg-desktop-portal");
    fs::create_dir(&location).unwrap();
    let template = location.join("gnome-portals.conf");
    fs::write(&template, NAUTILUS).unwrap();
    let base = inherited::find("ubuntu:GNOME", [vendor]).unwrap();
    assert_eq!(base, template);
    let path = dir.join("ubuntu-portals.conf");
    claim_chooser(
        (path.clone(), true, Some(base.clone())),
        preferred_for("ubuntu:GNOME"),
    )
    .unwrap();
    let claimed = fs::read_to_string(&path).unwrap();
    assert!(claimed.contains("default=hyprland;gtk\n"));
    assert!(claimed.contains("FileChooser=flea;gnome;gtk\n"));
    let vendor_update = "[preferred]\ndefault=gnome;gtk\n";
    fs::write(&template, vendor_update).unwrap();
    release_chooser(dir.path()).unwrap();
    assert!(!path.exists());
    claim_chooser(
        (path.clone(), true, Some(base)),
        preferred_for("ubuntu:GNOME"),
    )
    .unwrap();
    let claimed_again = fs::read_to_string(&path).unwrap();
    assert!(claimed_again.contains("default=gnome;gtk\n"));
    let own = "org.freedesktop.impl.portal.Secret=gnome-keyring\n";
    let edited = format!("{claimed_again}{own}");
    fs::write(&path, edited).unwrap();
    release_chooser(dir.path()).unwrap();
    let preserved = fs::read_to_string(path).unwrap();
    assert!(preserved.contains(own));
    assert!(!preserved.contains("FileChooser="));
}

#[test]
fn effective_conf_prefers_user_files_and_derives_the_new_override_name() {
    let dir = TestDir::new("chooser-effective");
    let vendor = dir.file("vendor.conf", "[preferred]\ndefault=gnome\n");
    let find = |desktops| {
        inherited::effective_conf(dir.path(), "flea --picker", desktops, |_| {
            Some(vendor.clone())
        })
        .unwrap()
    };
    let plain = dir.join("portals.conf");
    let desktop = dir.join("ubuntu-portals.conf");
    assert_eq!(
        find("ubuntu:GNOME"),
        (desktop.clone(), true, Some(vendor.clone()))
    );
    assert_eq!(find("../bad"), (plain.clone(), false, Some(vendor.clone())));

    fs::write(&plain, "[preferred]\ndefault=custom\n").unwrap();
    let target = find("ubuntu:GNOME");
    assert_eq!(target.0, plain);
    claim_chooser(target, "flea;gnome;gtk").unwrap();
    assert_eq!(
        fs::read_to_string(&plain).unwrap(),
        format!("{GROUP}\ndefault=custom\n{IFACE}=flea;gnome;gtk\n")
    );
    assert!(!desktop.exists());

    fs::write(&desktop, "[preferred]\ndefault=gtk\n").unwrap();
    assert_eq!(find("ubuntu:GNOME"), (desktop, true, None));
}

#[test]
fn the_vendor_resolver_checks_config_etc_data_home_and_data_dirs_in_order() {
    let dir = TestDir::new("chooser-root-order");
    let roots = ["config", "etc", "data-home", "data", "share"].map(|name| dir.dir(name));
    let files = roots.each_ref().map(|root| {
        let portal = root.join("xdg-desktop-portal");
        fs::create_dir(&portal).unwrap();
        let file = portal.join("gnome-portals.conf");
        fs::write(&file, NAUTILUS).unwrap();
        file
    });
    let resolve = || {
        inherited::resolve_in(
            "ubuntu:GNOME",
            roots[0].as_os_str(),
            Some(roots[2].clone()),
            roots[3].as_os_str(),
            &roots[1],
            &roots[4],
        )
    };
    for file in files {
        assert_eq!(resolve().as_ref(), Some(&file));
        dir.assert_contains(&file);
        fs::remove_file(file).unwrap();
    }
    assert_eq!(resolve(), None);
}

#[test]
fn reclaim_upgrades_a_legacy_plain_override_to_vendor_routing() {
    let dir = TestDir::new("chooser-legacy-inheritance");
    let vendor = dir.file("vendor.conf", "[preferred]\ndefault=kde\n");
    let path = dir.file("portals.conf", &format!("{GROUP}\n{IFACE}={PREFERRED}\n"));
    let target =
        inherited::effective_conf(dir.path(), "flea --picker", "KDE", |_| Some(vendor)).unwrap();
    assert_eq!(target.0, path);
    claim_chooser(target, preferred_for("KDE")).unwrap();
    let upgraded = fs::read_to_string(&path).unwrap();
    assert!(upgraded.contains("default=kde\n"));
    assert!(upgraded.contains("FileChooser=flea;kde;gtk\n"));
    release_chooser(dir.path()).unwrap();
    assert!(!path.exists());
}

#[test]
fn reclaim_keeps_user_edits_in_a_legacy_plain_override() {
    let dir = TestDir::new("chooser-legacy-edit");
    let vendor = dir.file("vendor.conf", "[preferred]\ndefault=kde\n");
    let text = format!("{GROUP}\n{IFACE}={PREFERRED}\nSecret=gnome-keyring\n");
    let path = dir.file("portals.conf", &text);
    let target =
        inherited::effective_conf(dir.path(), "flea --picker", "GNOME", |_| Some(vendor)).unwrap();
    assert!(target.2.is_some());
    claim_chooser(target, PREFERRED).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), text);
}

#[test]
fn reclaim_keeps_a_symlink_to_a_legacy_plain_override() {
    let dir = TestDir::new("chooser-legacy-symlink");
    let vendor = dir.file("vendor.conf", "[preferred]\ndefault=kde\n");
    let text = format!("{GROUP}\n{IFACE}={PREFERRED}\n");
    let managed = dir.file("managed.conf", &text);
    let path = dir.join("portals.conf");
    std::os::unix::fs::symlink(&managed, &path).unwrap();
    let target =
        inherited::effective_conf(dir.path(), "flea --picker", "GNOME", |_| Some(vendor)).unwrap();
    assert!(target.2.is_some());
    claim_chooser(target, PREFERRED).unwrap();
    assert_eq!(path.read_link().unwrap(), managed);
    assert_eq!(fs::read_to_string(path).unwrap(), text);
}
