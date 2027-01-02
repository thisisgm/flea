use super::icon::{is_valid_icon, DESKTOP_BASE_MAX, ICON_MARK};
use super::icon_tests::{
    legacy_route_a, legacy_route_b, IconFixture, LEGACY_ICON_MARK, PACKAGED_FLEA, STANDALONE_FLEA,
};
use super::*;

fn pad_to_exact(base: &str, target_len: usize) -> String {
    assert!(base.len() < target_len);
    let need = target_len - base.len();
    assert!(need >= 2);
    let mut out = String::with_capacity(target_len);
    out.push_str(base);
    out.push('#');
    for _ in 0..(need - 2) {
        out.push('x');
    }
    out.push('\n');
    assert_eq!(out.len(), target_len);
    out
}

#[test]
fn unicode_controls_line_separators_and_utf8_byte_limits_are_rejected() {
    for bad in [
        "alpha\u{0085}beta",
        "alpha\u{2028}beta",
        "alpha\u{2029}beta",
        "alpha\u{009f}beta",
        "folio\u{0085}",
        "\u{2028}folio",
        &"é".repeat(129),
    ] {
        assert!(!is_valid_icon(bad), "should reject {bad:?}");
        // Route B file carrying an invalid icon is left untouched as foreign.
        let f = IconFixture::new("com.thisisgm.flea\n");
        let bad_entry = STANDALONE_FLEA.replacen(
            "\nIcon=com.thisisgm.flea\n",
            &format!("\n{ICON_MARK}\nIcon={bad}\n"),
            1,
        );
        f.seed_standalone(&bad_entry);
        assert_eq!(f.claim().unwrap(), ALREADY_PINNED);
        assert_eq!(f.read_target(), bad_entry);
    }
    let exact_256 = "é".repeat(128);
    assert_eq!(exact_256.len(), 256);
    assert!(is_valid_icon(&exact_256));
}

#[test]
fn padded_65536_byte_legacy_overrides_migrate_cleanly_for_both_routes() {
    // Route A: >65536-byte legacy marked override matching packaged desktop is removed cleanly on claim.
    let f_a = IconFixture::new("com.thisisgm.flea\nchrome\n");
    f_a.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
    let padded_a = pad_to_exact(PACKAGED_FLEA, DESKTOP_BASE_MAX as usize);
    f_a.write_rel(
        "system-data/applications/com.thisisgm.flea.desktop",
        &padded_a,
    );
    let legacy_a = format!(
        "{MARK}\n{}",
        padded_a.replacen("\nIcon=com.thisisgm.flea\n", "\nIcon=folio\n", 1)
    );
    assert!(legacy_a.len() > DESKTOP_BASE_MAX as usize);
    f_a.write_rel(
        "data-home/applications/com.thisisgm.flea.desktop",
        &legacy_a,
    );
    assert_eq!(
        f_a.claim().unwrap(),
        "dock: already pinned; removed desktop icon override"
    );
    assert!(!f_a.target().exists());

    // Route B: >65536-byte legacy inline override restores exact 65536-byte base when manifest matches.
    let f_b = IconFixture::new("com.thisisgm.flea\nchrome\n");
    f_b.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
    let padded_b = pad_to_exact(STANDALONE_FLEA, DESKTOP_BASE_MAX as usize);
    let legacy_b = legacy_route_b(&padded_b, "folio");
    assert!(legacy_b.len() > DESKTOP_BASE_MAX as usize);
    f_b.seed_standalone_with_base(&legacy_b, &padded_b);
    assert_eq!(
        f_b.claim().unwrap(),
        "dock: already pinned; restored desktop icon"
    );
    assert_eq!(f_b.read_target(), padded_b);
}

#[test]
fn claim_and_off_skip_oversized_and_non_utf8_foreign_desktop_files_without_failing() {
    for (label, bytes) in [
        (
            "65537-byte foreign",
            pad_to_exact(STANDALONE_FLEA, DESKTOP_BASE_MAX as usize + 1).into_bytes(),
        ),
        (
            "70000-byte foreign",
            pad_to_exact(STANDALONE_FLEA, 70_000).into_bytes(),
        ),
        (
            "non-utf8 foreign",
            b"[Desktop Entry]\nName=\xff\xfeFlea\nIcon=custom\n".to_vec(),
        ),
    ] {
        let f = IconFixture::new("folio\n");
        let target = f.target();
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, &bytes).unwrap();
        assert_eq!(
            f.claim().unwrap(),
            "dock: com.thisisgm.flea pinned in place of folio",
            "{label}"
        );
        assert_eq!(fs::read(&target).unwrap(), bytes, "{label}");
        let absent = f.root.join("missing-dock");
        let rel = release_with_site_before(
            &absent,
            &f.state_dir(),
            Some(&f.site),
            Instant::now() + DOCK_DEFAULT_BUDGET,
        )
        .unwrap();
        assert_eq!(rel, SKIPPED, "{label}");
        assert_eq!(fs::read(&target).unwrap(), bytes, "{label}");
    }
}

#[test]
fn other_file_manager_icon_and_missing_record_preserve_user_edits_in_both_routes() {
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
    // With default-dock.txt recording folio, another manager's icon (or system-file-manager) is a user edit.
    for bad_icon in [
        "custom-nautilus-art",
        "org.gnome.Nautilus",
        "system-file-manager",
    ] {
        for mark in [MARK, LEGACY_ICON_MARK] {
            let f = IconFixture::new("com.thisisgm.flea\nchrome\n");
            seed_managers(&f);
            f.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
            let edited = legacy_route_a(mark, bad_icon);
            f.write_rel("data-home/applications/com.thisisgm.flea.desktop", &edited);
            assert_eq!(f.claim().unwrap(), ALREADY_PINNED, "route-a {bad_icon}");
            assert_eq!(f.read_target(), edited);
            assert_eq!(
                f.release().unwrap(),
                "dock: restored folio in place of com.thisisgm.flea"
            );
            assert_eq!(f.read_target(), edited, "route-a release {bad_icon}");
        }
        let fb = IconFixture::new("com.thisisgm.flea\nchrome\n");
        seed_managers(&fb);
        fb.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
        let edited_b = legacy_route_b(STANDALONE_FLEA, bad_icon);
        fb.seed_standalone_with_base(&edited_b, STANDALONE_FLEA);
        assert_eq!(fb.claim().unwrap(), ALREADY_PINNED, "route-b {bad_icon}");
        assert_eq!(fb.read_target(), edited_b);
        assert_eq!(
            fb.release().unwrap(),
            "dock: restored folio in place of com.thisisgm.flea"
        );
        assert_eq!(fb.read_target(), edited_b, "route-b release {bad_icon}");
    }

    // Positive control: exact recorded manager icon migrates cleanly for folio.desktop and Nautilus.
    let fp = IconFixture::new("com.thisisgm.flea\nchrome\n");
    seed_managers(&fp);
    fp.write_rel(
        "state/flea/default-dock.txt",
        &format!("{MARK}\nfolio.desktop\n"),
    );
    fp.seed_standalone_with_base(&legacy_route_b(STANDALONE_FLEA, "folio"), STANDALONE_FLEA);
    assert_eq!(
        fp.claim().unwrap(),
        "dock: already pinned; restored desktop icon"
    );
    assert_eq!(fp.read_target(), STANDALONE_FLEA);

    let fnaut = IconFixture::new("com.thisisgm.flea\nchrome\n");
    seed_managers(&fnaut);
    fnaut.write_rel(
        "state/flea/default-dock.txt",
        &format!("{MARK}\norg.gnome.Nautilus\n"),
    );
    let folio_edit = legacy_route_a(MARK, "folio");
    fnaut.write_rel(
        "data-home/applications/com.thisisgm.flea.desktop",
        &folio_edit,
    );
    assert_eq!(fnaut.claim().unwrap(), ALREADY_PINNED);
    assert_eq!(fnaut.read_target(), folio_edit);
    fnaut.write_rel(
        "data-home/applications/com.thisisgm.flea.desktop",
        &legacy_route_a(MARK, "custom-nautilus-art"),
    );
    assert_eq!(
        fnaut.claim().unwrap(),
        "dock: already pinned; removed desktop icon override"
    );
    assert!(!fnaut.target().exists());
}

#[test]
fn fresh_claim_and_pin_swap_never_grant_legacy_icon_ownership_to_new_undo_record() {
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
    let routes = |icon: &str| {
        [
            ("route-a-mark", legacy_route_a(MARK, icon), false),
            (
                "route-a-legacy",
                legacy_route_a(LEGACY_ICON_MARK, icon),
                false,
            ),
            ("route-b", legacy_route_b(STANDALONE_FLEA, icon), true),
        ]
    };

    // (a) No prior record + pre-existing Route A/B file -> fresh claim, repeat claim, and off all preserve it.
    for (label, content, is_b) in routes("folio") {
        let f = IconFixture::new("folio\nchrome\n");
        seed_managers(&f);
        if is_b {
            f.seed_standalone_with_base(&content, STANDALONE_FLEA);
        } else {
            f.write_rel("data-home/applications/com.thisisgm.flea.desktop", &content);
        }
        assert_eq!(
            f.claim().unwrap(),
            "dock: com.thisisgm.flea pinned in place of folio",
            "no-prior {label}"
        );
        assert_eq!(
            fs::read_to_string(f.state_dir().join(RECORD)).unwrap(),
            format!("{MARK}\nfolio\n{NO_LEGACY_ICON}\n")
        );
        assert_eq!(f.read_target(), content, "no-prior claim {label}");
        assert_eq!(
            f.claim().unwrap(),
            ALREADY_PINNED,
            "no-prior repeat {label}"
        );
        assert_eq!(f.read_target(), content, "no-prior repeat {label}");
        assert_eq!(
            f.release().unwrap(),
            "dock: restored folio in place of com.thisisgm.flea",
            "no-prior off {label}"
        );
        assert_eq!(f.read_target(), content, "no-prior off {label}");
    }

    // (b) Prior legacy Folio record + user-edited Icon=custom-nautilus-art -> pins change to Nautilus ->
    // first claim writes Nautilus with legacy-icon=none; repeat claim and off preserve the edit untouched!
    for (label, content, is_b) in routes("custom-nautilus-art") {
        let f = IconFixture::new("org.gnome.Nautilus\nchrome\n");
        seed_managers(&f);
        f.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
        if is_b {
            f.seed_standalone_with_base(&content, STANDALONE_FLEA);
        } else {
            f.write_rel("data-home/applications/com.thisisgm.flea.desktop", &content);
        }
        assert_eq!(
            f.claim().unwrap(),
            "dock: com.thisisgm.flea pinned in place of org.gnome.Nautilus",
            "swap {label}"
        );
        assert_eq!(
            fs::read_to_string(f.state_dir().join(RECORD)).unwrap(),
            format!("{MARK}\norg.gnome.Nautilus\n{NO_LEGACY_ICON}\n")
        );
        assert_eq!(f.read_target(), content, "swap claim {label}");
        assert_eq!(f.claim().unwrap(), ALREADY_PINNED, "swap repeat {label}");
        assert_eq!(f.read_target(), content, "swap repeat {label}");
        assert_eq!(
            f.release().unwrap(),
            "dock: restored org.gnome.Nautilus in place of com.thisisgm.flea",
            "swap off {label}"
        );
        assert_eq!(f.read_target(), content, "swap off {label}");
    }

    // (c) Positive control: genuine legacy 2-line Folio record + unmodified Folio Route A/B still migrates on swap.
    for (label, content, is_b) in routes("folio") {
        let f = IconFixture::new("org.gnome.Nautilus\nchrome\n");
        seed_managers(&f);
        f.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
        if is_b {
            f.seed_standalone_with_base(&content, STANDALONE_FLEA);
        } else {
            f.write_rel("data-home/applications/com.thisisgm.flea.desktop", &content);
        }
        let out = f.claim().unwrap();
        assert!(
            out.contains("pinned in place of org.gnome.Nautilus")
                && (out.contains("removed desktop icon override")
                    || out.contains("restored desktop icon")),
            "positive {label}: {out}"
        );
        if is_b {
            assert_eq!(f.read_target(), STANDALONE_FLEA, "positive {label}");
        } else {
            assert!(!f.target().exists(), "positive {label}");
        }
    }

    // (d) PendingCoPin with no usable prior ID preserves pre-existing Route A/B across claim and off.
    let pending_hash = pins_digest(&["com.thisisgm.flea".to_string(), "chrome".to_string()]);
    for (label, content, is_b) in routes("folio") {
        let f = IconFixture::new("com.thisisgm.flea\nchrome\n");
        seed_managers(&f);
        f.write_rel(
            "state/flea/default-dock.txt",
            &format!("{MARK}\nfolio\npending-copin {pending_hash}\n"),
        );
        if is_b {
            f.seed_standalone_with_base(&content, STANDALONE_FLEA);
        } else {
            f.write_rel("data-home/applications/com.thisisgm.flea.desktop", &content);
        }
        assert_eq!(f.claim().unwrap(), ALREADY_PINNED, "pending {label}");
        assert_eq!(
            fs::read_to_string(f.state_dir().join(RECORD)).unwrap(),
            format!("{MARK}\nfolio\n{NO_LEGACY_ICON}\n")
        );
        assert_eq!(f.read_target(), content, "pending claim {label}");
        assert_eq!(
            f.release().unwrap(),
            "dock: restored folio in place of com.thisisgm.flea",
            "pending off {label}"
        );
        assert_eq!(f.read_target(), content, "pending off {label}");
    }
}

#[path = "omarchydock_copin_icon_tests.rs"]
mod copin_icon_tests;
