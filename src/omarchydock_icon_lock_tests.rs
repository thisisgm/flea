use super::icon_tests::{legacy_route_b, IconFixture, PACKAGED_FLEA, STANDALONE_FLEA};
use super::*;
use std::thread;

fn lock_dir_exclusive(dir: &Path) -> File {
    let file = File::options()
        .custom_flags(crate::oflags::O_DIRECTORY)
        .read(true)
        .open(dir)
        .unwrap();
    file.lock().unwrap();
    file
}

fn drain_dir_lock(dir: &Path) {
    let _guard = lock_dir_exclusive(dir);
}

fn wait_for_dir_locked(dir: &Path) {
    let probe = File::options()
        .custom_flags(crate::oflags::O_DIRECTORY)
        .read(true)
        .open(dir)
        .unwrap();
    let limit = Instant::now() + Duration::from_secs(5);
    loop {
        match probe.try_lock() {
            Ok(()) => {
                let _ = probe.unlock();
                assert!(
                    Instant::now() < limit,
                    "timed out waiting for lock on {dir:?}"
                );
                thread::sleep(Duration::from_millis(5));
            }
            Err(fs::TryLockError::WouldBlock) => return,
            Err(fs::TryLockError::Error(err)) => panic!("probe lock failed: {err}"),
        }
    }
}

#[test]
fn data_dir_flock_serializes_migration_and_release_with_installer_and_same_inode() {
    // 1. Release waits on data-home/flea flock, then restores upgraded bytes cleanly.
    let f_rel = IconFixture::new("com.thisisgm.flea\nchrome\n");
    f_rel.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
    f_rel.seed_standalone_with_base(&legacy_route_b(STANDALONE_FLEA, "folio"), STANDALONE_FLEA);
    drain_dir_lock(&f_rel.state_dir());
    let data_lock = lock_dir_exclusive(&f_rel.site.data_dir());
    let prog = f_rel.program.clone();
    let state = f_rel.state_dir();
    let site = f_rel.site.clone();
    let handle = thread::spawn(move || {
        release_with_site_before(
            &prog,
            &state,
            Some(&site),
            Instant::now() + DOCK_DEFAULT_BUDGET,
        )
    });
    wait_for_dir_locked(&f_rel.state_dir());
    let upgraded_base = STANDALONE_FLEA.replace("Name=Flea\n", "Name=Flea 0.4.5\n");
    let upgraded_marked = legacy_route_b(&upgraded_base, "folio");
    f_rel.seed_standalone_with_base(&upgraded_marked, &upgraded_base);
    drop(data_lock);
    let rel_out = handle.join().unwrap().unwrap();
    assert!(rel_out.contains("restored desktop icon"), "{rel_out}");
    assert_eq!(fs::read_to_string(f_rel.target()).unwrap(), upgraded_base);

    // 2. Release with held data_dir flock preserves record on timeout, and succeeds once released.
    let f_norec = IconFixture::new("com.thisisgm.flea\nchrome\n");
    f_norec.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
    f_norec.seed_standalone_with_base(&legacy_route_b(STANDALONE_FLEA, "folio"), STANDALONE_FLEA);
    drain_dir_lock(&f_norec.state_dir());
    let data_lock = lock_dir_exclusive(&f_norec.site.data_dir());
    let err = release_with_site_before(
        &f_norec.program,
        &f_norec.state_dir(),
        Some(&f_norec.site),
        Instant::now() + Duration::from_millis(400),
    )
    .unwrap_err();
    assert!(err.contains("could not be locked"), "{err}");
    assert!(f_norec.state_dir().join(RECORD).is_file());
    drop(data_lock);
    assert_eq!(
        f_norec.release().unwrap(),
        "dock: nothing to undo, com.thisisgm.flea is no longer pinned; restored desktop icon"
    );
    assert_eq!(
        fs::read_to_string(f_norec.target()).unwrap(),
        STANDALONE_FLEA
    );

    // 3. Same inode for state_dir and data_dir does not self-deadlock.
    let f_same = IconFixture::new("folio\nchrome\n");
    f_same.write_rel(
        "data-home/flea/default-dock.txt",
        &format!("{MARK}\nfolio\n"),
    );
    f_same.write_rel(
        "data-home/applications/com.thisisgm.flea.desktop",
        &format!(
            "{MARK}\n{}",
            PACKAGED_FLEA.replacen("\nIcon=com.thisisgm.flea\n", "\nIcon=folio\n", 1)
        ),
    );
    f_same.root.dir("data-home/flea");
    let shared_dir = f_same.site.data_dir();
    let site = f_same.site.clone();
    let shared_for_claim = shared_dir.clone();
    let out = claim_with_site_before(
        &f_same.program,
        move || Ok(shared_for_claim),
        move || Ok(Some(site)),
        Instant::now() + DOCK_DEFAULT_BUDGET,
    )
    .unwrap();
    assert!(out.contains("removed desktop icon override"), "{out}");
    assert!(!f_same.target().exists());
}
