use super::*;
use crate::backend::trashdelete::recovery::batch::Batch;
use crate::backend::trashdelete::rename::{set_fail_putback, set_fail_same_dir_after_rename};
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt;

fn make_nested_tree(base: &Path, name: &str) -> PathBuf {
    let root = base.join(name);
    std::fs::create_dir_all(root.join("sub/deep")).unwrap();
    std::fs::write(root.join("a.txt"), b"a-body").unwrap();
    std::fs::write(root.join("sub/b.txt"), b"b-body").unwrap();
    std::fs::write(root.join("sub/deep/c.txt"), b"c-body").unwrap();
    root
}

#[test]
fn f1_missing_or_replaced_ancestor_keeps_record_and_reports() {
    let d = TestDir::new("gvfs-claim-f1");
    let (scratch, recovery) = (d.join("scratch"), d.join("recovery"));
    std::fs::create_dir_all(&scratch).unwrap();
    let _g = EnvGuard::start(true, true);

    // 1. Move t2 away, 2. Replace t2 with different inode, 3. Move t2/sub away, 4. Replace t2/sub with different inode.
    for (tag, move_sub, recreate) in [
        ("t2-missing", false, false),
        ("t2-replaced", false, true),
        ("sub-missing", true, false),
        ("sub-replaced", true, true),
    ] {
        let t2 = make_nested_tree(d.path(), tag);
        let (rev, q, qpath, rec, mut journal) = make_crash_journal(&t2, &recovery, &scratch);
        let c_off = find_node_offset(&rev, Path::new("sub/deep/c.txt"));
        journal.record_same_dir_claim(c_off).unwrap();
        drop(journal);
        let hidden_name = claim_name(&q, c_off);
        let orig_hidden = t2.join("sub/deep").join(&hidden_name);
        std::fs::rename(t2.join("sub/deep/c.txt"), &orig_hidden).unwrap();

        let moved_hidden = if move_sub {
            let moved = t2.join("sub-moved");
            std::fs::rename(t2.join("sub"), &moved).unwrap();
            if recreate {
                std::fs::create_dir(t2.join("sub")).unwrap();
            }
            moved.join("deep").join(&hidden_name)
        } else {
            let moved = d.join(&format!("{tag}-moved"));
            std::fs::rename(&t2, &moved).unwrap();
            if recreate {
                std::fs::create_dir(&t2).unwrap();
            }
            moved.join("sub/deep").join(&hidden_name)
        };

        let rep = recover(&recovery).unwrap();
        assert_eq!(
            (rep.recovered, rep.failures.len()),
            (0, 1),
            "{tag}: {:?}",
            rep.failures
        );
        assert!(
            rep.failures[0].contains(".entry-"),
            "{tag} N4 should name hidden item: {}",
            rep.failures[0]
        );
        if !move_sub && !recreate {
            assert!(
                rep.failures[0].contains("is gone"),
                "{tag} N5 should state folder is gone: {}",
                rep.failures[0]
            );
        }
        assert!(rec.exists(), "{tag}: recovery record was dropped");
        assert!(qpath.exists(), "{tag}: quarantine folder was removed");
        assert_eq!(std::fs::read(&moved_hidden).unwrap(), b"c-body");

        std::fs::remove_file(&rec).unwrap();
        std::fs::remove_dir(&qpath).unwrap();
    }
}

#[test]
fn f2_many_folders_recovers_under_1024_fd_limit() {
    let mut lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) }, 0);
    if lim.rlim_cur > 1024 && std::env::var_os("FLEA_F2_CHILD").is_none() {
        use std::os::unix::process::CommandExt as _;
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.arg("--exact")
            .arg("backend::trashdelete::gvfs_claim::tests::fix_tests::f2_many_folders_recovers_under_1024_fd_limit")
            .env("FLEA_F2_CHILD", "1");
        unsafe {
            cmd.pre_exec(|| {
                let mut r = libc::rlimit {
                    rlim_cur: 0,
                    rlim_max: 0,
                };
                if libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) == 0 {
                    r.rlim_cur = 1024.min(r.rlim_max);
                    libc::setrlimit(libc::RLIMIT_NOFILE, &r);
                }
                Ok(())
            });
        }
        let status = cmd.status().unwrap();
        assert!(
            status.success(),
            "child F2 test failed under ulimit -n 1024"
        );
        return;
    }

    let d = TestDir::new("gvfs-claim-f2");
    let (scratch, recovery) = (d.join("scratch"), d.join("recovery"));
    std::fs::create_dir_all(&scratch).unwrap();

    // Case 1: Authenticated share shape (quarantine move allowed, no same-dir claim offset).
    {
        let _g = EnvGuard::start(true, false);
        let root = d.join("auth-1100");
        std::fs::create_dir(&root).unwrap();
        for i in 0..1100 {
            std::fs::create_dir(root.join(format!("d{i:04}"))).unwrap();
        }
        let _ = make_crash_record(&root, &recovery, &scratch);
        assert_recover_ok(d.path(), &recovery);
    }

    // Case 2: Guest share shape (one claimed child in a 1,100-folder tree).
    {
        let _g = EnvGuard::start(true, true);
        let root = d.join("guest-1100");
        std::fs::create_dir(&root).unwrap();
        for i in 0..1100 {
            std::fs::create_dir(root.join(format!("d{i:04}"))).unwrap();
        }
        let leaf = root.join("d0550/leaf.txt");
        std::fs::write(&leaf, b"leaf-body").unwrap();
        let (rev, q, _, _, mut journal) = make_crash_journal(&root, &recovery, &scratch);
        let off = find_node_offset(&rev, Path::new("d0550/leaf.txt"));
        journal.record_same_dir_claim(off).unwrap();
        drop(journal);
        std::fs::rename(&leaf, root.join("d0550").join(claim_name(&q, off))).unwrap();
        assert_recover_ok(d.path(), &recovery);
        assert_eq!(std::fs::read(&leaf).unwrap(), b"leaf-body");
    }
}

#[test]
fn swap_between_check_and_hidden_rename_and_n1_stuck_path() {
    let d = TestDir::new("gvfs-claim-swap");
    let (scratch, recovery) = (d.join("scratch"), d.join("recovery"));
    std::fs::create_dir_all(&scratch).unwrap();
    let _g = EnvGuard::start(true, true);

    // 1. Swap between check and hidden rename, put-back succeeds -> refused, replacement kept.
    let f1 = d.join("swap1.txt");
    std::fs::write(&f1, b"original-1").unwrap();
    let r1 = prepare_review(&f1, &scratch);
    let err1 = r1
        .delete_after(&recovery, || {
            let tmp = d.join("swap1.new");
            std::fs::write(&tmp, b"replaced-1").unwrap();
            std::fs::rename(&tmp, &f1).unwrap();
        })
        .unwrap_err();
    assert_eq!(err1.outcome(), &Outcome::ItemChanged);
    assert_eq!(std::fs::read(&f1).unwrap(), b"replaced-1");
    assert_clean(d.path(), &recovery);

    // 2. Swap between check and hidden rename, put-back fails -> Stuck names the real hidden file (N1).
    let f2 = d.join("swap2.txt");
    std::fs::write(&f2, b"original-2").unwrap();
    let r2 = prepare_review(&f2, &scratch);
    set_fail_putback(true);
    let err2 = r2
        .delete_after(&recovery, || {
            let tmp = d.join("swap2.new");
            std::fs::write(&tmp, b"replaced-2").unwrap();
            std::fs::rename(&tmp, &f2).unwrap();
        })
        .unwrap_err();
    let Outcome::Stuck(Op::Delete, kept) = err2.outcome() else {
        panic!("expected Stuck, got {:?}", err2.outcome());
    };
    assert!(
        kept.file_name()
            .unwrap()
            .as_bytes()
            .ends_with(b".entry-0"),
        "N1: {}",
        kept.display()
    );
    assert_eq!(kept.parent().unwrap(), d.path());
    assert_eq!(std::fs::read(kept).unwrap(), b"replaced-2");
    assert_recover_fail(&recovery);
    assert_eq!(std::fs::read(kept).unwrap(), b"replaced-2");
}

#[test]
fn rename_error_after_server_applied_returns_stuck_and_recovers() {
    let d = TestDir::new("gvfs-claim-rename-err");
    let (scratch, recovery) = (d.join("scratch"), d.join("recovery"));
    std::fs::create_dir_all(&scratch).unwrap();
    let _g = EnvGuard::start(true, true);

    // Single file: rename applies hidden name then returns an error -> Stuck with real path + record kept.
    let f = d.join("applied.txt");
    std::fs::write(&f, b"keep-me").unwrap();
    set_fail_same_dir_after_rename(true);
    let err = prepare_review(&f, &scratch).delete(&recovery).unwrap_err();
    let Outcome::Stuck(Op::Delete, kept) = err.outcome() else {
        panic!("expected Stuck, got {:?}", err.outcome());
    };
    assert!(kept.file_name().unwrap().as_bytes().ends_with(b".entry-0"));
    assert!(kept.exists() && !f.exists());
    assert_recover_ok(d.path(), &recovery);
    assert_eq!(std::fs::read(&f).unwrap(), b"keep-me");

    // Directory child: rename applies hidden name then returns error -> Stuck with real child path + recovers.
    let tree = make_nested_tree(d.path(), "err-tree");
    set_fail_same_dir_after_rename(true);
    let err = prepare_review(&tree, &scratch)
        .delete(&recovery)
        .unwrap_err();
    let Outcome::Stuck(Op::Delete, kept) = err.outcome() else {
        panic!("expected Stuck, got {:?}", err.outcome());
    };
    assert_eq!(kept.parent().unwrap(), tree.join("sub/deep"));
    assert!(kept
        .file_name()
        .unwrap()
        .as_bytes()
        .windows(7)
        .any(|w| w == b".entry-"));
    assert!(kept.exists() && !tree.join("sub/deep/c.txt").exists());
    assert_recover_ok(d.path(), &recovery);
    assert_eq!(
        std::fs::read(tree.join("sub/deep/c.txt")).unwrap(),
        b"c-body"
    );
}

#[test]
fn batched_record_never_completes_while_same_dir_claim_is_open() {
    let d = TestDir::new("gvfs-claim-batch");
    let (scratch, recovery) = (d.join("scratch"), d.join("recovery"));
    std::fs::create_dir_all(&scratch).unwrap();
    let _g = EnvGuard::start(true, true);

    let f = d.join("batched.txt");
    std::fs::write(&f, b"batch-data").unwrap();
    let review = prepare_review(&f, &scratch);
    let mut batch = Batch::for_op(Op::Delete);
    let prepared = review
        .prepare_delete(&recovery, Some(batch.ticket(0)))
        .unwrap();
    batch.include(&prepared.journal, &prepared.parent).unwrap();
    batch.prepare().unwrap();

    set_fail_same_dir_after_rename(true);
    let err = review.delete_prepared(prepared, || {}).unwrap_err();
    let Outcome::Stuck(Op::Delete, kept) = err.outcome() else {
        panic!("expected Stuck, got {:?}", err.outcome());
    };
    assert!(kept.exists() && !f.exists());
    assert!(batch.finish().is_empty());
    // The record must still exist on disk and recover the hidden file cleanly.
    assert_recover_ok(d.path(), &recovery);
    assert_eq!(std::fs::read(&f).unwrap(), b"batch-data");

    // Direct guard + version-2 upgrade check: older builds reject version 2, open claim blocks cleanup.
    let f2 = d.join("guard.txt");
    std::fs::write(&f2, b"guard-data").unwrap();
    let (_, _, qpath, rec, mut journal) = make_crash_journal(&f2, &recovery, &scratch);
    assert!(std::fs::read(&rec).unwrap()[8..21] == *b"{\"version\":1,");
    journal.record_same_dir_claim(0).unwrap();
    assert!(std::fs::read(&rec).unwrap()[8..21] == *b"{\"version\":2,");
    let (parent, qdir) = (open_dir(d.path()).unwrap(), open_dir(&qpath).unwrap());
    assert!(journal.remove_empty(&qpath, &qdir, &parent).is_err());
    assert!(journal.complete_with(Some(Op::Delete)).is_err());
    assert!(rec.exists());
    assert_recover_ok(d.path(), &recovery);
}

fn append_raw(path: &Path, bytes: &[u8]) {
    let mut f = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    f.write_all(bytes).unwrap();
}

#[test]
fn f4_torn_tail_in_recovery_record_is_ignored_and_damage_refused() {
    let d = TestDir::new("gvfs-claim-f4");
    let (scratch, recovery) = (d.join("scratch"), d.join("recovery"));
    std::fs::create_dir_all(&scratch).unwrap();
    let _g = EnvGuard::start(true, true);

    let sample = encode_claim_offset(12345);
    let len_only = (sample.len() as u64).to_le_bytes().to_vec();
    let mut len_and_body = len_only.clone();
    len_and_body.extend_from_slice(&sample);

    // 1 & 2: Torn claim tail (length only, or length+body without closing length) after a tree record.
    for (tag, torn) in [("len-only", &len_only), ("no-trailer", &len_and_body)] {
        let t = make_nested_tree(d.path(), tag);
        let (_, _, _, rec) = make_crash_record(&t, &recovery, &scratch);
        append_raw(&rec, torn);
        assert_recover_ok(d.path(), &recovery);
        assert_eq!(std::fs::read(t.join("sub/deep/c.txt")).unwrap(), b"c-body");
    }

    // 3: Valid claim (hidden child on disk) followed by a second torn claim tail -> recovers prior claim.
    let t_prior = make_nested_tree(d.path(), "prior-claim");
    let (rev, q, _, rec, mut journal) = make_crash_journal(&t_prior, &recovery, &scratch);
    let c_off = find_node_offset(&rev, Path::new("sub/deep/c.txt"));
    journal.record_same_dir_claim(c_off).unwrap();
    drop(journal);
    std::fs::rename(
        t_prior.join("sub/deep/c.txt"),
        t_prior.join("sub/deep").join(claim_name(&q, c_off)),
    )
    .unwrap();
    append_raw(&rec, &len_and_body);
    assert_recover_ok(d.path(), &recovery);
    assert_eq!(std::fs::read(t_prior.join("sub/deep/c.txt")).unwrap(), b"c-body");

    // 4: Stray bytes behind FINISHED (full-disk partial claim overwritten by shorter completion marker).
    for (tag, drop_q) in [("stray-q", false), ("stray-noq", true)] {
        let f = d.join(&format!("{tag}.txt"));
        std::fs::write(&f, b"done").unwrap();
        let (_, _, qpath, rec) = make_crash_record_at(&f, &recovery, &scratch, Some(0));
        std::fs::remove_file(&f).unwrap();
        let mut m = Manifest::open_inactive(&rec).unwrap().unwrap();
        m.append(FINISHED).unwrap();
        drop(m);
        append_raw(&rec, b"0123456789ab");
        if drop_q {
            std::fs::remove_dir(&qpath).unwrap();
        }
        assert_recover_ok(d.path(), &recovery);
    }

    // 5: Damage at or above one full claim frame (>= 58 bytes) is refused and keeps record + quarantine.
    let t_bad = make_nested_tree(d.path(), "damaged");
    let (_, _, qpath, rec) = make_crash_record(&t_bad, &recovery, &scratch);
    append_raw(&rec, &[0x5au8; 64]);
    assert_recover_fail(&recovery);
    assert!(rec.exists() && qpath.exists());
    std::fs::remove_file(&rec).unwrap();
    std::fs::remove_dir(&qpath).unwrap();
}
