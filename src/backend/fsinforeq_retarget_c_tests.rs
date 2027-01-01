// Regression checks for per-root slot retirement across sibling-folder remounts and continuous reloads.
use super::*;

#[test]
fn sibling_folder_remount_retires_old_worker_and_blocks_resurrection() {
    let sandbox = super::super::super::super::testdir::TestDir::new("fsinfo-sibling-resurrect");
    let mount_point = sandbox.path().join("share");
    let photos = mount_point.join("photos");
    let music = mount_point.join("music");
    std::fs::create_dir_all(&photos).unwrap();
    std::fs::create_dir_all(&music).unwrap();

    let body_a = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/a rw\n",
        mount_point.display()
    );
    let body_b = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n31 1 0:10 / {} rw - cifs //nas/b rw\n",
        mount_point.display()
    );
    let (mut fs, rx, entered_rx, release_tx, calls) = gated_fs(42, 999, photos.clone());

    // Start and hold A(photos) as seq 1 on /mnt/share.
    let (info_a, class_a, _) = fs.answer_in(&photos, &body_a);
    assert!(info_a.is_none());
    assert_eq!(class_a, "network");
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("share-a worker must enter reader");

    // Mount B over /mnt/share and ask through sibling folder Q = music.
    let (info_b, class_b, _) = fs.answer_in(&music, &body_b);
    assert!(info_b.is_none());
    assert_eq!(class_b, "network");

    // Expose A again and return to P = photos BEFORE seq 1 finishes: seq 1 must stay retired.
    let (ret_info, ret_class, _) = fs.answer_in(&photos, &body_a);
    assert!(ret_info.is_none());
    assert_eq!(ret_class, "network");

    release_tx.send(()).unwrap();
    let mut done_a = next_done(&rx);
    done_a.info = figures(999);
    done_a.tagable = false;
    assert!(
        fs.finish(done_a, &photos).is_none(),
        "stale A(photos) worker must stay retired after sibling remount even when returning to A(photos)"
    );
    assert!(
        fs.tagable_shown(&photos),
        "retired A(photos) refusal must not leak"
    );

    // Draining retired seq 1 must dispatch one fresh A(photos) probe returning 42.
    let done_fresh = next_done(&rx);
    assert_eq!(done_fresh.dir, photos);
    assert_eq!(
        fs.finish(done_fresh, &photos).flatten().map(|i| i.free),
        Some(42),
        "fresh A(photos) probe must run after retired worker drains"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "only retired A(photos) and its fresh replacement should run"
    );
}

#[test]
fn sibling_folder_remount_offscreen_completion_never_caches_stale_figures() {
    let sandbox = super::super::super::super::testdir::TestDir::new("fsinfo-sibling-offscreen");
    let mount_point = sandbox.path().join("share");
    let photos = mount_point.join("photos");
    let music = mount_point.join("music");
    std::fs::create_dir_all(&photos).unwrap();
    std::fs::create_dir_all(&music).unwrap();

    let body_a = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/a rw\n",
        mount_point.display()
    );
    let body_b = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n31 1 0:10 / {} rw - cifs //nas/b rw\n",
        mount_point.display()
    );
    let (mut fs, rx, entered_rx, release_tx, _) = gated_fs(42, 999, photos.clone());

    let _ = fs.answer_in(&photos, &body_a);
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("share-a worker must enter reader");

    // Observe B through sibling Q = music, then finish A(photos) off-screen while Q is current.
    let _ = fs.answer_in(&music, &body_b);
    release_tx.send(()).unwrap();
    let mut done_a = next_done(&rx);
    done_a.info = figures(999);
    done_a.tagable = false;
    assert!(fs.finish(done_a, &music).is_none());

    // B(music) follow-up runs cleanly.
    let done_b = next_done(&rx);
    assert_eq!(done_b.dir, music);
    assert_eq!(
        fs.finish(done_b, &music).flatten().map(|i| i.free),
        Some(42)
    );

    // Returning to P = photos after A is exposed again must not surface stale 999 from cache.
    let (back_info, back_class, _) = fs.answer_in(&photos, &body_a);
    assert_eq!(back_class, "network");
    assert!(
        back_info.is_none(),
        "retired off-screen A(photos) must never cache stale 999"
    );
    let _ = next_done(&rx);
}

#[test]
fn continuous_same_mount_reload_coalesces_while_retired_worker_is_still_held() {
    let sandbox = super::super::super::super::testdir::TestDir::new("fsinfo-reload-retired-held");
    let share_a = sandbox.path().join("share-a");
    let share_b = sandbox.path().join("share-b");
    let link = sandbox.path().join("files");
    std::fs::create_dir(&share_a).unwrap();
    std::fs::create_dir(&share_b).unwrap();
    repoint_symlink(&link, &share_a);

    let body = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n\
         30 1 0:9 / {} rw - cifs //nas/a rw\n\
         31 1 0:10 / {} rw - cifs //nas/b rw\n",
        share_a.display(),
        share_b.display()
    );
    let (mut fs, rx, entered_rx, release_tx, calls) = gated_fs(42, 999, link.clone());

    // Hold share-a on link as seq 1, then switch link to share-b (seq 2).
    let _ = fs.answer_in(&link, &body);
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("share-a worker must enter reader");
    repoint_symlink(&link, &share_b);
    let _ = fs.answer_in(&link, &body);
    let mut done_b = next_done(&rx);
    assert_eq!(done_b.root, share_b);

    // Reload link on share-b BEFORE done_b finishes while retired share-a is still held.
    let _ = fs.answer_in(&link, &body);
    done_b.info = figures(42);
    done_b.tagable = false;
    assert_eq!(
        fs.finish(done_b, &link).flatten().map(|i| i.free),
        Some(42),
        "same-mount reload on share-b must coalesce and publish while retired share-a is held"
    );
    assert!(
        !fs.tagable(&link, "network"),
        "real share-b tag refusal must be honored"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "must not spawn a third worker when coalescing share-b"
    );

    // Releasing held share-a late must not overwrite share-b's figures or tag refusal.
    release_tx.send(()).unwrap();
    let mut done_a = next_done(&rx);
    done_a.info = figures(999);
    done_a.tagable = true;
    assert!(fs.finish(done_a, &link).is_none());
    assert!(!fs.tagable(&link, "network"));
}

#[test]
fn local_replacement_via_sibling_alias_retires_old_worker_and_blocks_resurrection() {
    let sandbox = super::super::super::super::testdir::TestDir::new("fsinfo-local-alias-resurrect");
    let mount_point = sandbox.path().join("share");
    let alias = sandbox.path().join("alias");
    let photos = mount_point.join("photos");
    let music = mount_point.join("music");
    let alias_music = alias.join("music");
    std::fs::create_dir_all(&photos).unwrap();
    std::fs::create_dir_all(&music).unwrap();
    repoint_symlink(&alias, &mount_point);

    let body_a = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/a rw\n",
        mount_point.display()
    );
    let body_local = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n31 1 0:31 / {} rw - ext4 /dev/b rw\n",
        mount_point.display()
    );
    let (mut fs, rx, entered_rx, release_tx, calls) = gated_fs(42, 999, photos.clone());

    // Start and hold A(photos) as seq 1 on share.
    let (info_a, class_a, _) = fs.answer_in(&photos, &body_a);
    assert!(info_a.is_none());
    assert_eq!(class_a, "network");
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("share-a worker must enter reader");

    // Replace share with a local ext4 mount and observe it through sibling symlink alias/music.
    let (info_local, class_local, _) = fs.answer_in(&alias_music, &body_local);
    assert_eq!(class_local, "");
    assert_eq!(info_local.map(|i| i.free), Some(42));

    // Expose A again and return to photos BEFORE seq 1 finishes: seq 1 must stay retired.
    let (ret_info, ret_class, _) = fs.answer_in(&photos, &body_a);
    assert!(ret_info.is_none());
    assert_eq!(ret_class, "network");

    release_tx.send(()).unwrap();
    let mut done_a = next_done(&rx);
    done_a.info = figures(999);
    done_a.tagable = false;
    assert!(
        fs.finish(done_a, &photos).is_none(),
        "stale A(photos) worker must stay retired after local sibling alias observation"
    );
    assert!(
        fs.tagable_shown(&photos),
        "retired A(photos) refusal must not leak after local sibling alias observation"
    );

    // Draining retired seq 1 must dispatch one fresh A(photos) probe returning 42.
    let done_fresh = next_done(&rx);
    assert_eq!(done_fresh.dir, photos);
    assert_eq!(
        fs.finish(done_fresh, &photos).flatten().map(|i| i.free),
        Some(42),
        "fresh A(photos) probe must run after retired worker drains"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        3,
        "retired A(photos), synchronous local alias read, and fresh A(photos) probe should run"
    );
}

#[test]
fn local_replacement_via_sibling_alias_offscreen_completion_never_caches_stale_figures() {
    let sandbox = super::super::super::super::testdir::TestDir::new("fsinfo-local-alias-offscreen");
    let mount_point = sandbox.path().join("share");
    let alias = sandbox.path().join("alias");
    let photos = mount_point.join("photos");
    let music = mount_point.join("music");
    let alias_music = alias.join("music");
    std::fs::create_dir_all(&photos).unwrap();
    std::fs::create_dir_all(&music).unwrap();
    repoint_symlink(&alias, &mount_point);

    let body_a = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/a rw\n",
        mount_point.display()
    );
    let body_local = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n31 1 0:31 / {} rw - ext4 /dev/b rw\n",
        mount_point.display()
    );
    let (mut fs, rx, entered_rx, release_tx, calls) = gated_fs(42, 999, photos.clone());

    let (info_a, class_a, _) = fs.answer_in(&photos, &body_a);
    assert!(info_a.is_none());
    assert_eq!(class_a, "network");
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("share-a worker must enter reader");

    // Observe local ext4 over share through sibling symlink alias/music, then finish seq 1 off-screen.
    let (info_local, class_local, _) = fs.answer_in(&alias_music, &body_local);
    assert_eq!(class_local, "");
    assert_eq!(info_local.map(|i| i.free), Some(42));

    release_tx.send(()).unwrap();
    let mut done_a = next_done(&rx);
    done_a.info = figures(999);
    done_a.tagable = false;
    assert!(fs.finish(done_a, &alias_music).is_none());

    // Returning to A(photos) must not surface stale 999 from cache and must run a fresh probe.
    let (back_info, back_class, _) = fs.answer_in(&photos, &body_a);
    assert_eq!(back_class, "network");
    assert!(
        back_info.is_none(),
        "retired off-screen A(photos) after local sibling alias must never cache stale 999"
    );
    let done_fresh = next_done(&rx);
    assert_eq!(done_fresh.dir, photos);
    assert_eq!(
        fs.finish(done_fresh, &photos).flatten().map(|i| i.free),
        Some(42),
        "fresh A(photos) probe must run after returning from local sibling alias"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        3,
        "retired A(photos), synchronous local alias read, and fresh A(photos) probe should run"
    );
}

#[path = "fsinforeq_retarget_d_tests.rs"]
mod outward_link_tests;
