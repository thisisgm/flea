// Regression checks for local replacement observed through an outward sibling symlink.
use super::*;

#[test]
fn local_replacement_via_outward_sibling_link_retires_old_worker_and_blocks_resurrection() {
    let sandbox =
        super::super::super::super::super::testdir::TestDir::new("fsinfo-outward-link-resurrect");
    let mount_point = sandbox.path().join("share");
    let outside = sandbox.path().join("outside");
    let photos = mount_point.join("photos");
    let outside_music = outside.join("music");
    let alias = mount_point.join("alias");
    let alias_music = alias.join("music");
    std::fs::create_dir_all(&photos).unwrap();
    std::fs::create_dir_all(&outside_music).unwrap();
    repoint_symlink(&alias, &outside);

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

    // Replace share with a local ext4 mount and observe through outward symlink share/alias/music.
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
        "stale A(photos) worker must stay retired after outward sibling link observation"
    );
    assert!(
        fs.tagable_shown(&photos),
        "retired A(photos) refusal must not leak after outward sibling link observation"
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
        "retired A(photos), synchronous local outward link read, and fresh A(photos) probe should run"
    );
}

#[test]
fn local_replacement_via_outward_sibling_link_offscreen_completion_never_caches_stale_figures() {
    let sandbox =
        super::super::super::super::super::testdir::TestDir::new("fsinfo-outward-link-offscreen");
    let mount_point = sandbox.path().join("share");
    let outside = sandbox.path().join("outside");
    let photos = mount_point.join("photos");
    let outside_music = outside.join("music");
    let alias = mount_point.join("alias");
    let alias_music = alias.join("music");
    std::fs::create_dir_all(&photos).unwrap();
    std::fs::create_dir_all(&outside_music).unwrap();
    repoint_symlink(&alias, &outside);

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

    // Observe local ext4 over share through outward symlink share/alias/music, then finish seq 1 off-screen.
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
        "retired off-screen A(photos) after outward sibling link must never cache stale 999"
    );
    let done_fresh = next_done(&rx);
    assert_eq!(done_fresh.dir, photos);
    assert_eq!(
        fs.finish(done_fresh, &photos).flatten().map(|i| i.free),
        Some(42),
        "fresh A(photos) probe must run after returning from outward sibling link"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        3,
        "retired A(photos), synchronous local outward link read, and fresh A(photos) probe should run"
    );
}
