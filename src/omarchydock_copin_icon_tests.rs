use super::icon_tests::{
    legacy_route_a, legacy_route_b, IconFixture, LEGACY_ICON_MARK, STANDALONE_FLEA,
};
use super::*;

fn read_pins(fx: &IconFixture) -> String {
    fs::read_to_string(fx.root.join("pins")).unwrap()
}

#[test]
fn pending_copin_fallback_never_grants_legacy_icon_ownership_across_claim_swap_and_off() {
    let expected_hash = pins_digest(&["com.thisisgm.flea".to_string(), "chrome".to_string()]);
    assert_eq!(
        expected_hash,
        "023e9811959018164e4b91129fb045dc6a7ce8ff1e4ebad7570473436706efb0"
    );
    let ambiguous_pending =
        format!("{MARK}\norg.gnome.Nautilus\npending-copin {expected_hash} folio\n");
    let seed_managers = |fx: &IconFixture| {
        fx.write_rel(
            "system-data/applications/folio.desktop",
            "[Desktop Entry]\nName=Folio\nIcon=folio\n",
        );
        fx.write_rel(
            "system-data/applications/org.gnome.Nautilus.desktop",
            "[Desktop Entry]\nName=Files\nIcon=custom-nautilus-art\n",
        );
    };
    let routes = [
        ("route-a-mark", legacy_route_a(MARK, "folio"), false),
        (
            "route-a-legacy",
            legacy_route_a(LEGACY_ICON_MARK, "folio"),
            false,
        ),
        ("route-b", legacy_route_b(STANDALONE_FLEA, "folio"), true),
    ];

    for (label, content, is_b) in &routes {
        // 1. Repeat claim on mismatched pins [chrome, com.thisisgm.flea] falls back to folio
        //    with legacy-icon=none, preserves desktop untouched, and keeps folio for dock undo.
        let f_claim = IconFixture::new("chrome\ncom.thisisgm.flea\n");
        seed_managers(&f_claim);
        f_claim.write_rel("state/flea/default-dock.txt", &ambiguous_pending);
        if *is_b {
            f_claim.seed_standalone_with_base(content, STANDALONE_FLEA);
        } else {
            f_claim.write_rel("data-home/applications/com.thisisgm.flea.desktop", content);
        }
        assert_eq!(f_claim.claim().unwrap(), ALREADY_PINNED, "claim {label}");
        assert_eq!(
            fs::read_to_string(f_claim.state_dir().join(RECORD)).unwrap(),
            format!("{MARK}\nfolio\n{NO_LEGACY_ICON}\n"),
            "claim fallback record {label}"
        );
        assert_eq!(f_claim.read_target(), *content, "claim desktop {label}");
        assert_eq!(
            f_claim.release().unwrap(),
            "dock: restored folio in place of com.thisisgm.flea",
            "post-claim off {label}"
        );
        assert_eq!(
            read_pins(&f_claim),
            "chrome\nfolio\n",
            "post-claim pins {label}"
        );
        assert_eq!(
            f_claim.read_target(),
            *content,
            "post-claim off desktop {label}"
        );

        // 2. Pin swap claim when a default manager is pinned preserves desktop untouched
        //    both on successful swap and on failed write fallback.
        let f_swap = IconFixture::new("org.gnome.Nautilus\nchrome\n");
        seed_managers(&f_swap);
        f_swap.write_rel("state/flea/default-dock.txt", &ambiguous_pending);
        if *is_b {
            f_swap.seed_standalone_with_base(content, STANDALONE_FLEA);
        } else {
            f_swap.write_rel("data-home/applications/com.thisisgm.flea.desktop", content);
        }
        assert_eq!(
            f_swap.claim().unwrap(),
            "dock: com.thisisgm.flea pinned in place of org.gnome.Nautilus",
            "swap {label}"
        );
        assert_eq!(
            fs::read_to_string(f_swap.state_dir().join(RECORD)).unwrap(),
            format!("{MARK}\norg.gnome.Nautilus\n{NO_LEGACY_ICON}\n"),
            "swap record {label}"
        );
        assert_eq!(f_swap.read_target(), *content, "swap desktop {label}");
        assert_eq!(
            f_swap.release().unwrap(),
            "dock: restored org.gnome.Nautilus in place of com.thisisgm.flea",
            "swap off {label}"
        );
        assert_eq!(f_swap.read_target(), *content, "swap off desktop {label}");

        // 2b. Failed co-pin swap restores folio with legacy-icon=none (never a 2-line record)
        //     and leaves the desktop file untouched.
        let f_fail = IconFixture::new("org.gnome.Nautilus\nchrome\ncom.thisisgm.flea\n");
        seed_managers(&f_fail);
        f_fail.write_rel("state/flea/default-dock.txt", &ambiguous_pending);
        f_fail.root.file("fail-write", "");
        if *is_b {
            f_fail.seed_standalone_with_base(content, STANDALONE_FLEA);
        } else {
            f_fail.write_rel("data-home/applications/com.thisisgm.flea.desktop", content);
        }
        assert!(f_fail.claim().is_err(), "failed swap {label}");
        assert_eq!(
            fs::read_to_string(f_fail.state_dir().join(RECORD)).unwrap(),
            format!("{MARK}\nfolio\n{NO_LEGACY_ICON}\n"),
            "failed swap restored record {label}"
        );
        assert_eq!(
            f_fail.read_target(),
            *content,
            "failed swap desktop {label}"
        );

        // 3. Direct off on mismatched pins [chrome, com.thisisgm.flea] restores folio in the dock
        //    while preserving Route A (both marks) and Route B desktop files untouched.
        let f_off = IconFixture::new("chrome\ncom.thisisgm.flea\n");
        seed_managers(&f_off);
        f_off.write_rel("state/flea/default-dock.txt", &ambiguous_pending);
        if *is_b {
            f_off.seed_standalone_with_base(content, STANDALONE_FLEA);
        } else {
            f_off.write_rel("data-home/applications/com.thisisgm.flea.desktop", content);
        }
        assert_eq!(
            f_off.release().unwrap(),
            "dock: restored folio in place of com.thisisgm.flea",
            "direct off {label}"
        );
        assert_eq!(
            read_pins(&f_off),
            "chrome\nfolio\n",
            "direct off pins {label}"
        );
        assert!(!f_off.state_dir().join(RECORD).exists());
        assert_eq!(f_off.read_target(), *content, "direct off desktop {label}");
    }
}

#[test]
fn bundled_packaged_route_a_override_releases_without_system_desktop_or_manifest() {
    let bundled = include_str!("../packaging/com.thisisgm.flea.desktop");
    let make_route_a = |mark: &str, body: &str| {
        format!(
            "{mark}\n{}",
            body.replacen("\nIcon=com.thisisgm.flea\n", "\nIcon=folio\n", 1)
        )
    };
    for mark in [MARK, LEGACY_ICON_MARK] {
        // Unmodified Route A override built from bundled desktop removes cleanly with empty system_data_dirs.
        let mut f = IconFixture::new("com.thisisgm.flea\nchrome\n");
        f.site.system_data_dirs.clear();
        f.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
        f.write_rel(
            "data-home/applications/com.thisisgm.flea.desktop",
            &make_route_a(mark, bundled),
        );
        assert_eq!(
            f.release().unwrap(),
            "dock: restored folio in place of com.thisisgm.flea; removed desktop icon override"
        );
        assert!(!f.target().exists());

        // Edited Route A override (changed Name= or Exec=) is preserved without system desktop or manifest.
        for (label, body) in [
            (
                "edited-name",
                bundled.replace("Name=Flea\n", "Name=My Flea\n"),
            ),
            (
                "edited-exec",
                bundled.replace("Exec=flea --gui %u\n", "Exec=/opt/flea --gui %u\n"),
            ),
        ] {
            let mut fe = IconFixture::new("com.thisisgm.flea\nchrome\n");
            fe.site.system_data_dirs.clear();
            fe.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
            let edited = make_route_a(mark, &body);
            fe.write_rel("data-home/applications/com.thisisgm.flea.desktop", &edited);
            assert_eq!(
                fe.release().unwrap(),
                "dock: restored folio in place of com.thisisgm.flea",
                "{label}"
            );
            assert_eq!(fe.read_target(), edited, "{label}");
        }
    }
}

#[test]
fn unreadable_manifest_propagates_error_and_preserves_legacy_record_until_repaired() {
    use std::os::unix::fs::PermissionsExt;

    // SAFETY: geteuid takes no arguments and cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let rec_text = format!("{MARK}\nfolio\n");
    let route_b = legacy_route_b(STANDALONE_FLEA, "folio");

    // 1. claim() with unreadable desktop-files.json returns Err, preserves 2-line record, succeeds after chmod 644.
    let fc = IconFixture::new("com.thisisgm.flea\nchrome\n");
    fc.write_rel("state/flea/default-dock.txt", &rec_text);
    fc.seed_standalone_with_base(&route_b, STANDALONE_FLEA);
    let manifest_c = fc.root.join("data-home/flea/desktop-files.json");
    fs::set_permissions(&manifest_c, fs::Permissions::from_mode(0o000)).unwrap();
    let claim_err = fc.claim().unwrap_err();
    assert!(claim_err.contains("desktop-files.json"), "{claim_err}");
    assert_eq!(
        fs::read_to_string(fc.state_dir().join(RECORD)).unwrap(),
        rec_text
    );
    assert_eq!(fc.read_target(), route_b);
    fs::set_permissions(&manifest_c, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        fc.claim().unwrap(),
        "dock: already pinned; restored desktop icon"
    );
    assert_eq!(fc.read_target(), STANDALONE_FLEA);

    // 2. release() with unreadable desktop-files.json returns Err, preserves 2-line record, and retry restores icon.
    let fr = IconFixture::new("com.thisisgm.flea\nchrome\n");
    fr.write_rel("state/flea/default-dock.txt", &rec_text);
    fr.seed_standalone_with_base(&route_b, STANDALONE_FLEA);
    let manifest_r = fr.root.join("data-home/flea/desktop-files.json");
    fs::set_permissions(&manifest_r, fs::Permissions::from_mode(0o000)).unwrap();
    let rel_err = fr.release().unwrap_err();
    assert!(rel_err.contains("desktop-files.json"), "{rel_err}");
    assert_eq!(
        fs::read_to_string(fr.state_dir().join(RECORD)).unwrap(),
        rec_text,
        "2-line legacy record must remain on disk so user can retry after fixing permissions"
    );
    assert_eq!(fr.read_target(), route_b);
    fs::set_permissions(&manifest_r, fs::Permissions::from_mode(0o644)).unwrap();
    let retry_out = fr.release().unwrap();
    assert!(
        retry_out.contains("no longer pinned") && retry_out.contains("restored desktop icon"),
        "retry release: {retry_out}"
    );
    assert_eq!(fr.read_target(), STANDALONE_FLEA);
    assert!(!fr.state_dir().join(RECORD).exists());
}
