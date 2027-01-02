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
