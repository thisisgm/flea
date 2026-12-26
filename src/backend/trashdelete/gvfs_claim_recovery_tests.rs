use super::*;

#[test]
fn gvfs_same_dir_recovery_settles_every_single_file_crash_state() {
    let d = TestDir::new("gvfs-claim-recover-file");
    let (scratch, recovery) = (d.join("scratch"), d.join("recovery"));
    std::fs::create_dir_all(&scratch).unwrap();
    let _g = EnvGuard::start(true, true);

    // 1. After record, before rename.
    let f1 = d.join("s1.txt");
    std::fs::write(&f1, b"s1-data").unwrap();
    let _ = make_crash_record(&f1, &recovery, &scratch);
    assert_recover_ok(d.path(), &recovery);
    assert_eq!(std::fs::read(&f1).unwrap(), b"s1-data");

    // 2. After rename to hidden name, before unlink.
    let f2 = d.join("s2.txt");
    std::fs::write(&f2, b"s2-data").unwrap();
    let (_, q2, _, _) = make_crash_record_at(&f2, &recovery, &scratch, Some(0));
    std::fs::rename(&f2, d.path().join(claim_name(&q2, 0))).unwrap();
    assert_recover_ok(d.path(), &recovery);
    assert_eq!(std::fs::read(&f2).unwrap(), b"s2-data");

    // 3. After unlink, before FINISHED.
    let f3 = d.join("s3.txt");
    std::fs::write(&f3, b"s3-data").unwrap();
    let _ = make_crash_record_at(&f3, &recovery, &scratch, Some(0));
    std::fs::remove_file(&f3).unwrap();
    assert_recover_ok(d.path(), &recovery);
    assert!(!f3.exists());

    // 4. After FINISHED before rmdir(quarantine), and 5. After rmdir before record delete.
    for (name, drop_q) in [("s4.txt", false), ("s5.txt", true)] {
        let f = d.join(name);
        std::fs::write(&f, b"data").unwrap();
        let (_, _, qpath, rev) = make_crash_record_at(&f, &recovery, &scratch, Some(0));
        std::fs::remove_file(&f).unwrap();
        let mut m = Manifest::open_inactive(&rev).unwrap().unwrap();
        m.append(FINISHED).unwrap();
        drop(m);
        if drop_q {
            std::fs::remove_dir(&qpath).unwrap();
        }
        assert_recover_ok(d.path(), &recovery);
    }

    // Refusals: tampered hidden claim and collision at original name both keep data.
    for (name, collide) in [("s6.txt", false), ("s7.txt", true)] {
        let f = d.join(name);
        std::fs::write(&f, b"orig").unwrap();
        let (_, q, qpath, rev) = make_crash_record_at(&f, &recovery, &scratch, Some(0));
        let hidden = d.path().join(claim_name(&q, 0));
        std::fs::rename(&f, &hidden).unwrap();
        if collide {
            std::fs::write(&f, b"new-user").unwrap();
        } else {
            std::fs::write(&hidden, b"tampered-longer").unwrap();
        }
        assert_recover_fail(&recovery);
        assert_eq!(
            std::fs::read(&hidden).unwrap(),
            if collide {
                b"orig".as_slice()
            } else {
                b"tampered-longer"
            }
        );
        if collide {
            assert_eq!(std::fs::read(&f).unwrap(), b"new-user");
        }
        for p in [&hidden, &rev] {
            std::fs::remove_file(p).unwrap();
        }
        std::fs::remove_dir(&qpath).unwrap();
    }
}

#[test]
fn gvfs_same_dir_recovery_settles_every_folder_crash_state() {
    let d = TestDir::new("gvfs-claim-recover-tree");
    let (scratch, recovery) = (d.join("scratch"), d.join("recovery"));
    std::fs::create_dir_all(&scratch).unwrap();
    let _g = EnvGuard::start(true, true);

    let make_tree = |name: &str| {
        let root = d.join(name);
        std::fs::create_dir_all(root.join("sub/deep")).unwrap();
        std::fs::write(root.join("a.txt"), b"a-body").unwrap();
        std::fs::write(root.join("sub/b.txt"), b"b-body").unwrap();
        std::fs::write(root.join("sub/deep/c.txt"), b"c-body").unwrap();
        root
    };

    // 1. After record, before any rename.
    let t1 = make_tree("t1");
    let _ = make_crash_record(&t1, &recovery, &scratch);
    assert_recover_ok(d.path(), &recovery);
    assert_eq!(std::fs::read(t1.join("sub/deep/c.txt")).unwrap(), b"c-body");

    // 2. After deep child file renamed to hidden name, before unlink.
    let t2 = make_tree("t2");
    let (rev2, q2, _, _, mut j2) = make_crash_journal(&t2, &recovery, &scratch);
    let c_off = find_node_offset(&rev2, Path::new("sub/deep/c.txt"));
    j2.record_same_dir_claim(c_off).unwrap();
    drop(j2);
    std::fs::rename(
        t2.join("sub/deep/c.txt"),
        t2.join("sub/deep").join(claim_name(&q2, c_off)),
    )
    .unwrap();
    assert_recover_ok(d.path(), &recovery);
    assert_eq!(std::fs::read(t2.join("sub/deep/c.txt")).unwrap(), b"c-body");
    assert_eq!(std::fs::read(t2.join("sub/b.txt")).unwrap(), b"b-body");

    // 3. After deep child unlinked, before empty subfolder renamed.
    let t3 = make_tree("t3");
    let (rev3, _, _, _, mut j3) = make_crash_journal(&t3, &recovery, &scratch);
    let c3_off = find_node_offset(&rev3, Path::new("sub/deep/c.txt"));
    j3.record_same_dir_claim(c3_off).unwrap();
    drop(j3);
    std::fs::remove_file(t3.join("sub/deep/c.txt")).unwrap();
    assert_recover_ok(d.path(), &recovery);
    assert!(!t3.join("sub/deep/c.txt").exists());
    assert_eq!(std::fs::read(t3.join("sub/b.txt")).unwrap(), b"b-body");

    // 4. After empty subfolder renamed to hidden name, before rmdir.
    let t4 = make_tree("t4");
    let (rev4, q4, _, _, mut j4) = make_crash_journal(&t4, &recovery, &scratch);
    let deep_off = find_node_offset(&rev4, Path::new("sub/deep"));
    j4.record_same_dir_claim(deep_off).unwrap();
    drop(j4);
    std::fs::remove_file(t4.join("sub/deep/c.txt")).unwrap();
    std::fs::rename(
        t4.join("sub/deep"),
        t4.join("sub").join(claim_name(&q4, deep_off)),
    )
    .unwrap();
    assert_recover_ok(d.path(), &recovery);
    assert!(t4.join("sub/deep").is_dir());

    // 5. After root folder renamed to parent/<q>.entry-0, before rmdir, and 6. After root removed.
    for (name, unlink_root) in [("t5", false), ("t6", true)] {
        let t = make_tree(name);
        let (_, q, _, _) = make_crash_record_at(&t, &recovery, &scratch, Some(0));
        for f in ["sub/deep/c.txt", "sub/b.txt", "a.txt"] {
            std::fs::remove_file(t.join(f)).unwrap();
        }
        for sub in ["sub/deep", "sub"] {
            std::fs::remove_dir(t.join(sub)).unwrap();
        }
        if unlink_root {
            std::fs::remove_dir(&t).unwrap();
        } else {
            std::fs::rename(&t, d.path().join(claim_name(&q, 0))).unwrap();
        }
        assert_recover_ok(d.path(), &recovery);
        assert_eq!(t.is_dir(), !unlink_root);
    }

    // Refusal: tampered hidden child in its own folder is kept and reported.
    let t7 = make_tree("t7");
    let (rev7, q7, qpath7, rec7, mut j7) = make_crash_journal(&t7, &recovery, &scratch);
    let c7_off = find_node_offset(&rev7, Path::new("sub/deep/c.txt"));
    j7.record_same_dir_claim(c7_off).unwrap();
    drop(j7);
    let hidden7 = t7.join("sub/deep").join(claim_name(&q7, c7_off));
    std::fs::rename(t7.join("sub/deep/c.txt"), &hidden7).unwrap();
    std::fs::write(&hidden7, b"tampered-child").unwrap();
    assert_recover_fail(&recovery);
    assert_eq!(std::fs::read(&hidden7).unwrap(), b"tampered-child");
    for p in [&hidden7, &rec7] {
        std::fs::remove_file(p).unwrap();
    }
    std::fs::remove_dir(&qpath7).unwrap();
}
