use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::{symlink, PermissionsExt};

#[test]
fn update_workdir_refuses_links_and_shared_storage() {
    let root = TestDir::new("update-cache");
    let dir = root.dir("cache");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let link = root.join("link");
    symlink(&dir, &link).unwrap();
    assert!(owned_dir(&dir, 0o077).is_ok());
    assert!(owned_dir(&link, 0o077).is_err());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o770)).unwrap();
    assert!(owned_dir(&dir, 0o077).is_err());
    assert!(owned_dir(&dir, 0o022).is_err());
}

#[test]
fn update_workdir_checks_parents_of_a_private_directory() {
    let root = TestDir::new("update-cache-parent");
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let parent = root.dir("shared");
    let private = root.dir("shared/private");
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o772)).unwrap();
    assert!(owned_dir(&private, 0o077).is_ok());
    assert!(trusted_ancestry(&private).is_err());
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o1772)).unwrap();
    assert!(trusted_ancestry(&private).is_ok());
}

#[test]
fn update_workdir_cleans_its_marked_space() {
    let root = TestDir::new("update-workdir");
    let work = WorkDir::new(root.path()).unwrap();
    let path = work.path().to_path_buf();
    assert!(path.join(MARKER).is_file());
    drop(work);
    assert!(!path.exists());
}

fn private_dir(path: &Path) {
    fs::DirBuilder::new().mode(0o700).create(path).unwrap();
}

fn nightly_asset() -> String {
    format!(
        "flea-nightly-0.4.4nightly.20261210.42-2-{}.pkg.tar.zst",
        std::env::consts::ARCH
    )
}

fn signal_ready(marker: &Path) {
    fs::OpenOptions::new()
        .append(true)
        .open(marker)
        .unwrap()
        .write_all(TERMINAL_READY)
        .unwrap();
}

#[test]
fn update_workdir_sweep_preserves_a_live_partial_download() {
    let root = TestDir::new("update-live-download");
    let cache = root.join("flea-updates");
    private_dir(&cache);
    let work = WorkDir::download(&cache).unwrap();
    let partial = work.path().join(nightly_asset());
    fs::write(&partial, b"partial").unwrap();

    drop(WorkDir::download(&cache).unwrap());

    assert_eq!(fs::read(partial).unwrap(), b"partial");
}

#[test]
fn update_workdir_handoff_holds_its_lock_until_the_terminal_is_ready() {
    use std::sync::mpsc;
    use std::thread;

    let root = TestDir::new("update-handoff");
    let cache = root.join("flea-updates");
    private_dir(&cache);
    let mut work = WorkDir::download(&cache).unwrap();
    let path = work.path().to_owned();
    let marker = work.marker();
    let package = path.join(nightly_asset());
    fs::write(&package, b"download").unwrap();
    let (launched, pending) = mpsc::channel();
    let (finished, result) = mpsc::channel();

    thread::scope(|scope| {
        scope.spawn(move || {
            let status = work.hand_off_with_timeout(
                || {
                    launched.send(()).unwrap();
                    Ok(())
                },
                Duration::from_secs(3),
            );
            drop(work);
            finished.send(status).unwrap();
        });
        pending.recv().unwrap();
        assert_eq!(
            result.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        drop(WorkDir::download(&cache).unwrap());
        assert_eq!(fs::read(&package).unwrap(), b"download");
        assert_eq!(fs::read(&marker).unwrap(), LOCK_PROTOCOL);

        let terminal = open_dir(&path).unwrap();
        terminal.lock_shared().unwrap();
        signal_ready(&marker);
        result.recv().unwrap().unwrap();
        drop(WorkDir::download(&cache).unwrap());
        assert_eq!(fs::read(&package).unwrap(), b"download");
        // Unlock explicitly so a concurrent sibling test's fork() cannot hold the BSD flock past drop().
        terminal.unlock().unwrap();
        drop(terminal);
        drop(WorkDir::download(&cache).unwrap());
        assert!(!path.exists());
    });
}

#[test]
fn update_workdir_handoff_reports_a_terminal_without_readiness() {
    let root = TestDir::new("update-timeout");
    let work_path = {
        let mut work = WorkDir::new(root.path()).unwrap();
        let result = work.hand_off_with_timeout(|| Ok(()), Duration::ZERO);
        assert!(result.unwrap_err().contains("did not signal readiness"));
        work.path().to_owned()
    };
    assert!(work_path.is_dir());
}

#[test]
fn update_workdir_handoff_observes_readiness_after_a_fast_terminal_removes_the_marker() {
    let root = TestDir::new("update-fast-terminal");
    let mut work = WorkDir::new(root.path()).unwrap();
    let marker = work.marker();
    work.hand_off_with_timeout(
        || {
            signal_ready(&marker);
            fs::remove_file(marker).unwrap();
            Ok(())
        },
        Duration::ZERO,
    )
    .unwrap();
}

#[test]
fn update_workdir_sweep_preserves_a_waiting_legacy_reader_and_reclaims_safe_leftovers() {
    let root = TestDir::new("update-legacy-handoff");
    let cache = root.join("flea-updates");
    private_dir(&cache);
    let legacy = cache.join(".flea-update-99-0");
    let stale = cache.join(".flea-update-99-1");
    let r8 = cache.join(".flea-update-99-1700000000000000000-0");
    let asset = nightly_asset();
    for path in [&legacy, &stale, &r8] {
        private_dir(path);
        fs::write(path.join(MARKER), b"").unwrap();
        fs::write(path.join(&asset), b"old package").unwrap();
    }
    for path in [stale.clone(), stale.join(MARKER)] {
        fs::File::open(path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
    }

    let (release, wait) = std::sync::mpsc::channel();
    let (started, delayed) = std::sync::mpsc::sync_channel(0);
    let package = legacy.join(asset);
    std::thread::scope(|scope| {
        let reader = scope.spawn(move || {
            started.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(3)).unwrap();
            fs::read(package).unwrap()
        });
        delayed.recv().unwrap();
        drop(WorkDir::download(&cache).unwrap());
        release.send(()).unwrap();
        assert_eq!(reader.join().unwrap(), b"old package");
        assert!(legacy.is_dir());
        assert!(!stale.exists());
        assert!(!r8.exists());
    });
}

#[test]
fn update_workdir_sweep_leaves_unmarked_dirs_links_and_other_files_alone() {
    let root = TestDir::new("update-prune");
    let cache = root.join("flea-updates");
    private_dir(&cache);
    let unmarked = cache.join(".flea-update-99-1700000000000000000-0");
    private_dir(&unmarked);
    let package = unmarked.join(nightly_asset());
    fs::write(&package, b"foreign package").unwrap();
    let foreign = cache.join(".flea-update-99-1700000000000000000-1");
    private_dir(&foreign);
    fs::write(foreign.join(MARKER), LOCK_PROTOCOL).unwrap();
    let unrelated = foreign.join(format!(
        "flea-vinvalid-linux-{}.tar.gz",
        std::env::consts::ARCH
    ));
    fs::write(&unrelated, b"foreign").unwrap();
    let target = cache.join("link-target");
    private_dir(&target);
    fs::write(target.join(MARKER), LOCK_PROTOCOL).unwrap();
    let linked_package = target.join(nightly_asset());
    fs::write(&linked_package, b"linked package").unwrap();
    let link = cache.join(".flea-update-99-1700000000000000000-2");
    symlink(&target, &link).unwrap();

    drop(WorkDir::download(&cache).unwrap());

    assert_eq!(fs::read(package).unwrap(), b"foreign package");
    assert!(link.is_symlink());
    assert_eq!(fs::read(linked_package).unwrap(), b"linked package");
    assert!(foreign.join(MARKER).is_file());
    assert_eq!(fs::read(&unrelated).unwrap(), b"foreign");
}
