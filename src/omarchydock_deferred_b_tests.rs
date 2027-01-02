use super::swap_tests::SwapDock;
use super::*;

#[test]
fn release_persists_confirmed_record_before_failed_undo_write() {
    let previous = format!("{MARK}\norg.gnome.Nautilus\n");
    let confirmed_folio = format!("{MARK}\nfolio\n{NO_LEGACY_ICON}\n");
    let budget = Duration::from_millis(600);

    for (with_prior, mode) in [
        (false, "fail-write"),
        (false, "ignore-write"),
        (true, "fail-write"),
        (true, "ignore-write"),
    ] {
        // Co-pinned claim lands [Flea, chrome] with failed readback, leaving PendingCoPin.
        let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
        if with_prior {
            dock.seed_record(&previous);
        }
        dock.root.file("fail-read-after-write", "");
        assert!(dock.claim_within(budget).is_err());
        assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
        assert!(fs::read_to_string(dock.record())
            .unwrap()
            .contains("pending-copin "));

        // Release verifies [Flea, chrome], persists Confirmed(folio), then undo write fails.
        fs::remove_file(dock.root.join("fail-read-after-write")).unwrap();
        fs::remove_file(dock.root.join("fail-read")).unwrap();
        dock.root.file(mode, "");
        assert!(
            dock.release().is_err(),
            "with_prior={with_prior}, mode={mode}: failed undo write must error"
        );
        assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
        assert_eq!(
            fs::read_to_string(dock.record()).unwrap(),
            confirmed_folio,
            "with_prior={with_prior}, mode={mode}: confirmed record must persist before undo write"
        );

        // User appends an unrelated pin and retries --default off; folio must still be restored.
        fs::remove_file(dock.root.join(mode)).unwrap();
        dock.root.file("pins", "com.thisisgm.flea\nchrome\nkitty\n");
        assert_eq!(
            dock.release().unwrap(),
            "dock: restored folio in place of com.thisisgm.flea",
            "with_prior={with_prior}, mode={mode}: retry must restore folio after append"
        );
        assert_eq!(dock.pins(), "folio\nchrome\nkitty\n");
        assert!(!dock.record().exists());
    }
}

#[test]
fn release_stops_before_pin_write_when_confirming_pending_record_fails() {
    let budget = Duration::from_millis(600);
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    dock.root.file("fail-read-after-write", "");
    assert!(dock.claim_within(budget).is_err());
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");

    fs::remove_file(dock.root.join("fail-read-after-write")).unwrap();
    fs::remove_file(dock.root.join("fail-read")).unwrap();
    dock.root.file("calls", "");
    dock.root.file("block-promote", "");

    let err = dock.release().unwrap_err();
    assert!(
        err.contains(&format!("could not replace {}", dock.record().display())),
        "{err}"
    );
    assert_eq!(dock.calls(), "read\n");
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
    assert!(
        fs::read_to_string(dock.dir().join("default-dock.txt.before-promote"))
            .unwrap()
            .contains("pending-copin ")
    );
}

fn seed_pending_copin_folio() -> SwapDock {
    let budget = Duration::from_millis(600);
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    dock.root.file("fail-read-after-write", "");
    assert!(dock.claim_within(budget).is_err());
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
    assert!(fs::read_to_string(dock.record())
        .unwrap()
        .contains("pending-copin "));
    fs::remove_file(dock.root.join("fail-read-after-write")).unwrap();
    fs::remove_file(dock.root.join("fail-read")).unwrap();
    dock.root.file("calls", "");
    dock
}

#[test]
fn release_refuses_concurrent_regular_file_replacement_during_promotion() {
    let replacement = "# external concurrent record\norg.gnome.Nautilus\n";

    // PendingCoPin record replaced by a different regular file during helper read.
    let dock = seed_pending_copin_folio();
    dock.root.file("replace-record-on-read", replacement);
    dock.root.file("fail-write", "");

    let err = dock.release().unwrap_err();
    assert!(
        err.contains(&format!("could not replace {}", dock.record().display()))
            && err.contains("concurrently"),
        "{err}"
    );
    assert_eq!(fs::read_to_string(dock.record()).unwrap(), replacement);
    assert_eq!(dock.calls(), "read\n");
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
    assert!(
        fs::read_to_string(dock.dir().join("default-dock.txt.before-promote"))
            .unwrap()
            .contains("pending-copin ")
    );

    // Confirmed record replaced by a different regular file during helper read.
    let dock = SwapDock::new("com.thisisgm.flea\nchrome\n");
    dock.seed_record(&format!("{MARK}\nfolio\n"));
    dock.root.file("replace-record-on-read", replacement);
    dock.root.file("fail-write", "");

    let err = dock.release().unwrap_err();
    assert!(
        err.contains(&format!("could not replace {}", dock.record().display()))
            && err.contains("concurrently"),
        "{err}"
    );
    assert_eq!(fs::read_to_string(dock.record()).unwrap(), replacement);
    assert_eq!(dock.calls(), "read\n");
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
}

#[test]
fn release_refuses_concurrent_symlink_replacement_during_promotion() {
    let outside_body = "outside symlink target must remain untouched\n";

    let dock = seed_pending_copin_folio();
    dock.root.file("symlink-target", outside_body);
    dock.root.file("symlink-record-on-read", "");
    dock.root.file("fail-write", "");

    let err = dock.release().unwrap_err();
    assert!(
        err.contains(&format!("could not replace {}", dock.record().display()))
            && err.contains("concurrently"),
        "{err}"
    );
    assert!(
        fs::symlink_metadata(dock.record())
            .unwrap()
            .file_type()
            .is_symlink(),
        "concurrent symlink at record path must remain untouched"
    );
    assert_eq!(
        fs::read_to_string(dock.root.join("symlink-target")).unwrap(),
        outside_body
    );
    assert_eq!(dock.calls(), "read\n");
    assert_eq!(dock.pins(), "com.thisisgm.flea\nchrome\n");
    assert!(
        fs::read_to_string(dock.dir().join("default-dock.txt.before-promote"))
            .unwrap()
            .contains("pending-copin ")
    );
}

#[test]
fn release_preserves_concurrent_replacement_before_post_undo_cleanup() {
    let replacement = "# newer concurrent undo record\norg.gnome.Nautilus\n";
    let confirmed_folio = format!("{MARK}\nfolio\n{NO_LEGACY_ICON}\n");

    // Promoted PendingCoPin replaced during undo write must preserve the new file on cleanup.
    let dock = seed_pending_copin_folio();
    dock.root.file("replace-record-on-write", replacement);

    let err = dock.release().unwrap_err();
    assert!(
        err.contains("could not be removed") && err.contains("concurrently"),
        "{err}"
    );
    assert_eq!(dock.pins(), "folio\nchrome\n");
    assert_eq!(fs::read_to_string(dock.record()).unwrap(), replacement);
    assert_eq!(
        fs::read_to_string(dock.dir().join("default-dock.txt.before-cleanup")).unwrap(),
        confirmed_folio
    );

    // Existing Confirmed record replaced during undo write must also preserve the new file.
    let dock = SwapDock::new("com.thisisgm.flea\nchrome\n");
    dock.seed_record(&confirmed_folio);
    dock.root.file("replace-record-on-write", replacement);

    let err = dock.release().unwrap_err();
    assert!(
        err.contains("could not be removed") && err.contains("concurrently"),
        "{err}"
    );
    assert_eq!(dock.pins(), "folio\nchrome\n");
    assert_eq!(fs::read_to_string(dock.record()).unwrap(), replacement);
}

fn assert_first_create_post_publish_conflict(ignore_write: bool) {
    let sentinel = "# concurrent save sentinel\norg.gnome.Nautilus\n";
    let dock = SwapDock::new("folio\nchrome\ncom.thisisgm.flea\n");
    if ignore_write {
        dock.root.file("ignore-write", "");
    }
    assert!(!dock.record().exists());
    let backup = dock
        .dir()
        .join("default-dock.txt.before-concurrent-replace");
    let backup_hook = backup.clone();
    let hook_hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hook_hits_inner = std::sync::Arc::clone(&hook_hits);

    let result = dock.claim_after_first_create(move |path| {
        hook_hits_inner.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        fs::rename(path, &backup_hook).unwrap();
        let staged = path.with_extension("txt.concurrent");
        fs::write(&staged, sentinel).unwrap();
        fs::rename(&staged, path).unwrap();
    });

    assert_eq!(hook_hits.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(
        fs::read_to_string(dock.record()).ok().as_deref(),
        Some(sentinel),
        "ignore_write={ignore_write}: concurrent sentinel must survive untouched (result={result:?})"
    );
    let err = result.unwrap_err();
    assert!(
        err.contains(&format!("could not replace {}", dock.record().display()))
            && err.contains("concurrently"),
        "ignore_write={ignore_write}: {err}"
    );
    assert_eq!(
        dock.calls(),
        "read\nread\n",
        "ignore_write={ignore_write}: only the initial reads may run before conflict abort"
    );
    assert_eq!(dock.pins(), "folio\nchrome\ncom.thisisgm.flea\n");
    assert!(
        fs::read_to_string(&backup)
            .unwrap()
            .contains("pending-copin "),
        "published record moved aside by hook must be the staged pending-copin record"
    );
}

#[test]
fn claim_refuses_concurrent_replacement_after_first_create_publish_normal() {
    assert_first_create_post_publish_conflict(false);
}

#[test]
fn claim_refuses_concurrent_replacement_after_first_create_publish_ignore_write() {
    assert_first_create_post_publish_conflict(true);
}
