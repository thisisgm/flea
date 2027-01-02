use super::swap_tests::SwapDock;
use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn drop_only_folio_with_timeout_or_failed_readback_never_claims_personal_pin() {
    let previous = format!("{MARK}\norg.gnome.Nautilus\n");
    let budget = Duration::from_millis(600);

    for mode in ["stall-after-write", "fail-read-after-write"] {
        // Without a prior record: intended list was [Flea, chrome], live is [chrome, Flea].
        // Deferred verification sees the digest mismatch and leaves [chrome, Flea] untouched.
        let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
        dock.root.file("drop-only-folio", "");
        dock.root.file(mode, "");
        assert!(dock.claim_within(budget).is_err(), "{mode} must fail");
        assert!(dock.calls().contains("write\n"));
        assert_eq!(dock.pins(), "chrome\ncom.thisisgm.flea\n");
        let rec_text = fs::read_to_string(dock.record()).unwrap();
        assert!(rec_text.len() < 1024);

        fs::remove_file(dock.root.join("drop-only-folio")).unwrap();
        fs::remove_file(dock.root.join(mode)).unwrap();
        let _ = fs::remove_file(dock.root.join("fail-read"));
        assert_eq!(dock.release().unwrap(), NO_RECORD, "{mode} without prior");
        assert_eq!(dock.pins(), "chrome\ncom.thisisgm.flea\n");
        assert!(!dock.record().exists());

        // With a prior record: deferred verification does NOT adopt folio; a retry preserves
        // prior provenance, and direct release executes only the prior Nautilus undo.
        let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
        dock.seed_record(&previous);
        dock.root.file("drop-only-folio", "");
        dock.root.file(mode, "");
        assert!(dock.claim_within(budget).is_err(), "{mode} with prior");
        assert_eq!(dock.pins(), "chrome\ncom.thisisgm.flea\n");

        fs::remove_file(dock.root.join("drop-only-folio")).unwrap();
        fs::remove_file(dock.root.join(mode)).unwrap();
        let _ = fs::remove_file(dock.root.join("fail-read"));
        assert_eq!(
            dock.release().unwrap(),
            "dock: restored org.gnome.Nautilus in place of com.thisisgm.flea",
            "{mode} with prior must execute prior undo, never folio"
        );
        assert_eq!(dock.pins(), "chrome\norg.gnome.Nautilus\n");
        assert!(!dock.record().exists());

        // Retry with another default present after drop-only-folio mismatch preserves prior ID.
        let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
        dock.seed_record(&previous);
        dock.root.file("drop-only-folio", "");
        dock.root.file(mode, "");
        assert!(dock.claim_within(budget).is_err());
        fs::remove_file(dock.root.join("drop-only-folio")).unwrap();
        fs::remove_file(dock.root.join(mode)).unwrap();
        let _ = fs::remove_file(dock.root.join("fail-read"));
        dock.root
            .file("pins", "org.gnome.Nautilus\nchrome\ncom.thisisgm.flea\n");
        dock.root.file("fail-write", "");
        assert!(dock.claim().is_err());
        assert_eq!(
            fs::read_to_string(dock.record()).unwrap(),
            format!("{MARK}\norg.gnome.Nautilus\n{NO_LEGACY_ICON}\n")
        );
    }
}

#[test]
fn chrome_folio_flea_exact_landed_swap_with_timeout_or_failed_readback_restores_folio() {
    let previous = format!("{MARK}\norg.gnome.Nautilus\n");
    let budget = Duration::from_millis(600);

    for (with_prior, mode) in [
        (false, "stall-after-write"),
        (false, "fail-read-after-write"),
        (true, "stall-after-write"),
        (true, "fail-read-after-write"),
    ] {
        // Starting from [chrome, folio, Flea], exact swap lands [chrome, Flea], which matches
        // expected_hash even though it has the same pins as the drop-only-folio bug from [folio, chrome, Flea].
        let dock = SwapDock::new("chrome\nfolio\ncom.thisisgm.flea\n");
        if with_prior {
            dock.seed_record(&previous);
        }
        dock.root.file(mode, "");
        assert!(dock.claim_within(budget).is_err());
        assert!(dock.calls().contains("write\n"));
        assert_eq!(dock.pins(), "chrome\ncom.thisisgm.flea\n");

        fs::remove_file(dock.root.join(mode)).unwrap();
        let _ = fs::remove_file(dock.root.join("fail-read"));
        assert_eq!(
            dock.release().unwrap(),
            "dock: restored folio in place of com.thisisgm.flea",
            "with_prior={with_prior}, mode={mode}"
        );
        assert_eq!(dock.pins(), "chrome\nfolio\n");
        assert!(!dock.record().exists());
    }
}

#[test]
fn duplicate_flea_with_timeout_or_failed_readback_never_corrupts_personal_pin() {
    let previous = format!("{MARK}\norg.gnome.Nautilus\n");
    let budget = Duration::from_millis(600);

    for mode in ["stall-after-write", "fail-read-after-write"] {
        // Without prior record: duplicate [Flea, chrome, Flea] does not match [Flea, chrome].
        let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
        dock.root.file("duplicate-flea", "");
        dock.root.file(mode, "");
        assert!(dock.claim_within(budget).is_err());
        assert_eq!(
            dock.pins(),
            "com.thisisgm.flea\nchrome\ncom.thisisgm.flea\n"
        );

        fs::remove_file(dock.root.join("duplicate-flea")).unwrap();
        fs::remove_file(dock.root.join(mode)).unwrap();
        let _ = fs::remove_file(dock.root.join("fail-read"));
        assert_eq!(dock.release().unwrap(), NO_RECORD);
        assert_eq!(
            dock.pins(),
            "com.thisisgm.flea\nchrome\ncom.thisisgm.flea\n"
        );
        assert!(!dock.record().exists());

        // With prior record: executes prior Nautilus undo rather than folio.
        let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
        dock.seed_record(&previous);
        dock.root.file("duplicate-flea", "");
        dock.root.file(mode, "");
        assert!(dock.claim_within(budget).is_err());

        fs::remove_file(dock.root.join("duplicate-flea")).unwrap();
        fs::remove_file(dock.root.join(mode)).unwrap();
        let _ = fs::remove_file(dock.root.join("fail-read"));
        assert_eq!(
            dock.release().unwrap(),
            "dock: restored org.gnome.Nautilus in place of com.thisisgm.flea"
        );
        assert_eq!(
            dock.pins(),
            "org.gnome.Nautilus\nchrome\ncom.thisisgm.flea\n"
        );
        assert!(!dock.record().exists());
    }
}

#[test]
fn pending_copin_record_rejects_malformed_hashes_and_keeps_legacy_two_line_records() {
    let valid_hash = "0".repeat(64);
    for bad in [
        format!("{MARK}\nfolio\npending-copin\n"),
        format!("{MARK}\nfolio\npending-copin abc123\n"),
        format!("{MARK}\nfolio\npending-copin {}\n", "A".repeat(64)),
        format!("{MARK}\nfolio\npending-copin {valid_hash} unknown.desktop\n"),
        format!("{MARK}\nfolio\npending-copin {valid_hash} folio extra\n"),
    ] {
        let dock = SwapDock::new("folio\nchrome\n");
        dock.seed_record(&bad);
        assert!(
            dock.release().is_err(),
            "must reject malformed record: {bad}"
        );
        assert!(dock.calls().is_empty());
    }

    // Legacy 2-line Confirmed record with .desktop suffix remains readable.
    let dock = SwapDock::new("com.thisisgm.flea\nchrome\n");
    dock.seed_record(&format!("{MARK}\norg.gnome.Nautilus.desktop\n"));
    assert_eq!(
        dock.release().unwrap(),
        "dock: restored org.gnome.Nautilus.desktop in place of com.thisisgm.flea"
    );
    assert_eq!(dock.pins(), "org.gnome.Nautilus.desktop\nchrome\n");
    assert!(!dock.record().exists());
}

#[test]
fn expired_deadline_and_slow_or_noisy_dock_helper_are_bounded() {
    let dir = TestDir::new("omarchy-dock-bounded");
    let marker = dir.join("spawned");
    let expired = dir.script(
        "expired",
        &format!("#!/bin/sh\n: > '{}'\n", marker.display()),
    );
    let mut rem = DOCK_STDERR_FORWARD_MAX;
    let err = run_before(&expired, "pinned", &[], Instant::now(), &mut rem).unwrap_err();
    assert!(err.contains("timed out"), "{err}");
    assert!(!marker.exists());

    let pid_file = dir.join("child.pid");
    let slow = dir.script(
        "slow",
        &format!(
            "#!/bin/sh\nsleep 30 >/dev/null 2>&1 & echo $! > '{}'\nwait\n",
            pid_file.display()
        ),
    );
    let err = run_before(
        &slow,
        "pinned",
        &[],
        Instant::now() + Duration::from_millis(250),
        &mut rem,
    )
    .unwrap_err();
    assert!(err.contains("timed out"), "{err}");
    let pid = fs::read_to_string(&pid_file).unwrap();
    let proc_path = Path::new("/proc").join(pid.trim());
    let wait = Instant::now();
    while proc_path.exists() && wait.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!proc_path.exists());

    let noisy = dir.script(
        "noisy",
        "#!/bin/sh\nhead -c 20000 /dev/zero | tr '\\0' 'D' >&2\nexit 1\n",
    );
    let err = run_before(
        &noisy,
        "pinned",
        &[],
        Instant::now() + Duration::from_secs(5),
        &mut rem,
    )
    .unwrap_err();
    assert!(err.contains("exceeded limit"), "{err}");
}

#[test]
fn no_default_retry_reconciles_mismatch_pending_record_before_later_reorder_and_off() {
    let previous = format!("{MARK}\norg.gnome.Nautilus\n");
    let budget = Duration::from_millis(600);

    // Without a prior record: drop-only-folio + fail-read-after-write leaves pending-copin.
    // A healthy retry on [chrome, Flea] sees the mismatch, removes pending-copin, and returns
    // ALREADY_PINNED so reordering to [Flea, chrome] later leaves the personal pin untouched.
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    dock.root.file("drop-only-folio", "");
    dock.root.file("fail-read-after-write", "");
    assert!(dock.claim_within(budget).is_err());
    assert_eq!(dock.pins(), "chrome\ncom.thisisgm.flea\n");
    assert!(dock.record().is_file());

    fs::remove_file(dock.root.join("drop-only-folio")).unwrap();
    fs::remove_file(dock.root.join("fail-read-after-write")).unwrap();
    fs::remove_file(dock.root.join("fail-read")).unwrap();
    assert_eq!(dock.claim().unwrap(), ALREADY_PINNED);
    assert!(
        !dock.record().exists(),
        "mismatch retry must remove pending-copin marker"
    );

    dock.root.file("pins", "com.thisisgm.flea\nchrome\n");
    assert_eq!(dock.release().unwrap(), NO_RECORD);
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");

    // With a prior Nautilus record: mismatch retry restores Confirmed(org.gnome.Nautilus), so a
    // later reorder to [Flea, chrome] and release restores Nautilus rather than folio.
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    dock.seed_record(&previous);
    dock.root.file("drop-only-folio", "");
    dock.root.file("fail-read-after-write", "");
    assert!(dock.claim_within(budget).is_err());
    assert_eq!(dock.pins(), "chrome\ncom.thisisgm.flea\n");

    fs::remove_file(dock.root.join("drop-only-folio")).unwrap();
    fs::remove_file(dock.root.join("fail-read-after-write")).unwrap();
    fs::remove_file(dock.root.join("fail-read")).unwrap();
    assert_eq!(dock.claim().unwrap(), ALREADY_PINNED);
    assert_eq!(
        fs::read_to_string(dock.record()).unwrap(),
        format!("{MARK}\norg.gnome.Nautilus\n{NO_LEGACY_ICON}\n"),
        "mismatch retry must restore prior Confirmed(org.gnome.Nautilus) without legacy icon authority"
    );

    dock.root.file("pins", "com.thisisgm.flea\nchrome\n");
    assert_eq!(
        dock.release().unwrap(),
        "dock: restored org.gnome.Nautilus in place of com.thisisgm.flea"
    );
    assert_eq!(dock.pins(), "org.gnome.Nautilus\nchrome\n");
    assert!(!dock.record().exists());

    // NO_DEFAULT status arm (neither default nor Flea pinned): retry also clears pending-copin.
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    dock.root.file("drop-only-folio", "");
    dock.root.file("fail-read-after-write", "");
    assert!(dock.claim_within(budget).is_err());
    fs::remove_file(dock.root.join("drop-only-folio")).unwrap();
    fs::remove_file(dock.root.join("fail-read-after-write")).unwrap();
    fs::remove_file(dock.root.join("fail-read")).unwrap();
    dock.root.file("pins", "chrome\n");
    assert_eq!(dock.claim().unwrap(), NO_DEFAULT);
    assert!(!dock.record().exists());
}

#[test]
fn no_default_retry_promotes_exact_landed_pending_record_before_later_append_and_off() {
    let previous = format!("{MARK}\norg.gnome.Nautilus\n");
    let confirmed_folio = format!("{MARK}\nfolio\n{NO_LEGACY_ICON}\n");
    let budget = Duration::from_millis(600);

    for with_prior in [false, true] {
        // [chrome, folio, Flea] lands exact [chrome, Flea] with failed readback.
        // Healthy retry observes the exact digest match and promotes to Confirmed(folio).
        let dock = SwapDock::new("chrome\nfolio\ncom.thisisgm.flea\n");
        if with_prior {
            dock.seed_record(&previous);
        }
        dock.root.file("fail-read-after-write", "");
        assert!(dock.claim_within(budget).is_err());
        assert_eq!(dock.pins(), "chrome\ncom.thisisgm.flea\n");

        fs::remove_file(dock.root.join("fail-read-after-write")).unwrap();
        fs::remove_file(dock.root.join("fail-read")).unwrap();
        assert_eq!(dock.claim().unwrap(), ALREADY_PINNED);
        assert_eq!(
            fs::read_to_string(dock.record()).unwrap(),
            confirmed_folio,
            "with_prior={with_prior}: retry must promote exact match to Confirmed(folio)"
        );

        // User appends an unrelated pin after retry; --default off must still restore folio.
        dock.root.file("pins", "chrome\ncom.thisisgm.flea\nkitty\n");
        assert_eq!(
            dock.release().unwrap(),
            "dock: restored folio in place of com.thisisgm.flea",
            "with_prior={with_prior}: release must still restore folio after unrelated append"
        );
        assert_eq!(dock.pins(), "chrome\nfolio\nkitty\n");
        assert!(!dock.record().exists());
    }
}
