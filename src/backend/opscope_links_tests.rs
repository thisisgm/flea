use super::tests::{archive_work, copy_work, make_ops, push_job, s};
use super::walk::remote_of;
use super::*;
use crate::backend::jobs::State;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::symlink;

fn sshfs_table(mounts: &[&Path]) -> MountTable {
    let mut text = String::from("1 0 8:1 / / rw - ext4 /dev/vda rw\n");
    for (idx, m) in mounts.iter().enumerate() {
        let id = idx + 2;
        text.push_str(&format!(
            "{id} 1 0:9{id} / {} rw - fuse.sshfs host:/export rw\n",
            m.display()
        ));
    }
    MountTable::parse(&text)
}

#[test]
fn a_remote_mount_is_found_through_links_before_anything_on_it_is_read() {
    let d = TestDir::new("opscope-links");
    let (remote, inner) = (d.dir("remote"), d.join("remote/inner"));
    let table = sshfs_table(&[&remote, &d.join("far")]);
    // Reading this link would answer with the other mount.
    symlink(d.join("far"), &inner).unwrap();
    symlink(&remote, d.join("near")).unwrap();
    symlink(Path::new("near/inner"), d.join("nested")).unwrap();
    symlink(Path::new("loop"), d.join("loop")).unwrap();
    d.dir("plain");
    for path in [
        "remote/inner/x",
        "near/inner/x",
        "nested/x",
        "plain/../near/x",
    ] {
        assert_eq!(
            remote_of(&d.join(path), &table),
            Some(remote.clone()),
            "{path}"
        );
    }
    assert!(["plain/x", "loop/x"]
        .iter()
        .all(|path| remote_of(&d.join(path), &table).is_none()));
}

#[test]
fn middle_links_and_their_parents_are_protected_for_source_and_dest() {
    let d = TestDir::new("opscope-midlink");
    let (hop, deep, real, other) = (
        d.dir("hop"),
        d.dir("deep"),
        d.dir("deep/real"),
        d.dir("other"),
    );
    let _item = d.file("deep/real/a.txt", "a");
    let l2 = hop.join("l2");
    symlink(&real, &l2).unwrap();
    let l1 = d.join("l1");
    symlink(Path::new("hop/l2"), &l1).unwrap();
    let table = MountTable::parse("1 0 8:1 / / rw - ext4 /dev/vda rw\n");

    for (label, work) in [
        (
            "source",
            copy_work(vec![l1.join("a.txt")], other.clone(), true),
        ),
        ("dest", copy_work(vec![other.join("x")], l1.clone(), true)),
    ] {
        let mut ops = make_ops();
        push_job(&mut ops, 1, "move", State::Running, Some(work));
        for (target, to) in [
            (&l1, "l1_r"),
            (&l2, "l2_r"),
            (&hop, "hop_r"),
            (&real, "real_r"),
            (&deep, "deep_r"),
        ] {
            let parent = target.parent().unwrap();
            assert!(
                blocks_in(&ops, (parent, Some(target), Some(to), None), &table),
                "{label}: rename of {} must be refused",
                target.display()
            );
        }
        assert!(
            !blocks_in(&ops, (&hop, None, Some("fresh"), None), &table),
            "{label}: mkdir in hop"
        );
    }
}

#[test]
fn local_link_into_remote_mount_and_its_parent_are_protected_for_source_and_dest() {
    let d = TestDir::new("opscope-remotelink");
    let (home, mnt, other) = (d.dir("home"), d.dir("mnt"), d.dir("other"));
    let _unrelated = d.file("home/unrelated.txt", "u");
    let nas_mnt = mnt.canonicalize().unwrap().join("nas");
    let home_nas = home.join("nas");
    symlink(&nas_mnt, &home_nas).unwrap();
    let table = sshfs_table(&[&nas_mnt]);

    for (label, work) in [
        (
            "source",
            copy_work(vec![home_nas.join("big.bin")], other.clone(), true),
        ),
        (
            "dest",
            copy_work(vec![other.join("x")], home_nas.join("dst"), true),
        ),
        (
            "dest_root",
            copy_work(vec![other.join("x")], home_nas.clone(), true),
        ),
    ] {
        let mut ops = make_ops();
        push_job(&mut ops, 1, "move", State::Running, Some(work));
        for (target, to) in [
            (&home_nas, "nas2"),
            (&home, "home2"),
            (&nas_mnt, "nas_mnt2"),
        ] {
            let parent = target.parent().unwrap();
            assert!(
                blocks_in(&ops, (parent, Some(target), Some(to), None), &table),
                "{label}: rename of {} must be refused",
                target.display()
            );
        }
        assert!(
            !blocks_in(
                &ops,
                (
                    &home,
                    Some(&home.join("unrelated.txt")),
                    Some("u2.txt"),
                    None
                ),
                &table
            ),
            "{label}: unrelated rename beside link"
        );
    }
}

#[test]
fn extract_archive_protects_middle_links_and_remote_archive_links() {
    let d = TestDir::new("opscope-arc-midlink");
    let (hop, deep, ep, other) = (d.dir("hop"), d.dir("deep"), d.dir("ep"), d.dir("other"));
    let real_zip = d.file("deep/b.zip", "zip");
    let z2 = hop.join("z2");
    symlink(&real_zip, &z2).unwrap();
    let z1 = d.join("z1");
    symlink(Path::new("hop/z2"), &z1).unwrap();
    let table = MountTable::parse("1 0 8:1 / / rw - ext4 /dev/vda rw\n");

    let mut ops = make_ops();
    let w = archive_work(false, vec![], z1.clone(), ep.join("out"));
    push_job(&mut ops, 1, "extract", State::Running, Some(w));
    for (target, to) in [
        (&z1, "z1_r"),
        (&z2, "z2_r"),
        (&hop, "hop_r"),
        (&real_zip, "b2.zip"),
        (&deep, "deep_r"),
    ] {
        let parent = target.parent().unwrap();
        assert!(
            blocks_in(&ops, (parent, Some(target), Some(to), None), &table),
            "extract: rename of {} must be refused",
            target.display()
        );
    }
    assert!(!blocks_in(&ops, (&other, None, Some("ok"), None), &table));
    assert!(!blocks_in(&ops, (&hop, None, Some("fresh"), None), &table));

    let mnt = d.dir("mnt").canonicalize().unwrap();
    let nas_mnt = mnt.join("nas");
    let rhop = d.dir("rhop");
    let rz2 = rhop.join("rz2");
    symlink(nas_mnt.join("b.zip"), &rz2).unwrap();
    let rz1 = d.join("rz1");
    symlink(Path::new("rhop/rz2"), &rz1).unwrap();
    let rtable = sshfs_table(&[&nas_mnt]);
    let mut rops = make_ops();
    let rw = archive_work(false, vec![], rz1.clone(), ep.join("rout"));
    push_job(&mut rops, 2, "extract", State::Running, Some(rw));
    for (target, to) in [
        (&rz1, "rz1_r"),
        (&rz2, "rz2_r"),
        (&rhop, "rhop_r"),
        (&nas_mnt, "n2"),
    ] {
        let parent = target.parent().unwrap();
        assert!(
            blocks_in(&rops, (parent, Some(target), Some(to), None), &rtable),
            "remote extract: rename of {} must be refused",
            target.display()
        );
    }
    assert!(!blocks_in(&rops, (&other, None, Some("ok"), None), &rtable));
}

#[test]
fn trash_scope_classifies_symlinked_remote_trash_without_touching_it_and_dedups_mounts() {
    let d = TestDir::new("opscope-trash-remote-link");
    let (local_dir, mnt, other) = (d.dir("local"), d.dir("mnt"), d.dir("other"));
    let remote_mnt = mnt.canonicalize().unwrap().join("nas");
    // Link home share into a remote mount whose target does not exist on disk:
    // plain table.is_remote + symlink_metadata().is_ok() would follow the link and classify it as missing (sources).
    let home_share = d.join("share");
    symlink(remote_mnt.join("share"), &home_share).unwrap();
    let home_trash = home_share.join("Trash");
    let table = sshfs_table(&[&remote_mnt]);

    let sources: Vec<PathBuf> = (0..256)
        .map(|i| local_dir.join(format!("f{i:03}.txt")))
        .collect();
    let mut scope = trash_scope_in(&sources, home_trash.clone(), vec![], &table);
    scope.proof = Proof::fixture();
    assert!(
        scope.targets.contains(&home_trash),
        "symlinked remote Trash root must be classified as target without lstat"
    );
    assert!(
        !scope.sources.contains(&home_trash),
        "symlinked remote Trash root must not fall through to sources"
    );
    // Distinct mounts only: 256 files on one mount add at most 2 missing topdir Trash roots, not 512.
    assert!(scope.sources.len() <= sources.len() + 2);

    let mut ops = make_ops();
    let (id, _) = ops.claim_transfer();
    ops.live_scope = Some((id, scope));
    assert!(blocks_in(
        &ops,
        (
            home_share.parent().unwrap(),
            Some(&home_share),
            Some("share2"),
            None
        ),
        &table
    ));
    assert!(!blocks_in(&ops, (&other, None, Some("ok"), None), &table));
    let _ = s(&other);
}

#[test]
fn parent_dir_source_does_not_skip_other_conflicting_sources() {
    let d = TestDir::new("opscope-dotdot-src");
    let (work, other, dst) = (d.dir("work"), d.dir("other"), d.dir("dst"));
    d.dir("other/sub");
    let target = d.file("work/a.txt", "a");
    let dotdot = other.join("sub/..");
    let table = MountTable::parse("1 0 8:1 / / rw - ext4 /dev/vda rw\n");
    for sources in [vec![target.clone(), dotdot.clone()], vec![dotdot, target.clone()]] {
        let mut ops = make_ops();
        push_job(&mut ops, 1, "copy", State::Running, Some(copy_work(sources, dst.clone(), false)));
        assert!(blocks_in(&ops, (&work, Some(&target), Some("b.txt"), None), &table));
        assert!(!blocks_in(&ops, (&work, None, Some("fresh"), None), &table));
    }
}

#[test]
fn remote_mount_parent_dir_escape_fails_closed() {
    let d = TestDir::new("opscope-remote-dotdot");
    let (mnt, local_dir, other) = (d.dir("mnt"), d.dir("mnt/local_dir"), d.dir("other"));
    let nas_mnt = mnt.canonicalize().unwrap().join("nas");
    let table = sshfs_table(&[&nas_mnt]);
    let escaped = nas_mnt.join("../local_dir");
    assert!(remote_of(&escaped, &table).is_none());
    let mut ops = make_ops();
    let w = copy_work(vec![escaped.join("a.txt")], other, false);
    push_job(&mut ops, 1, "copy", State::Running, Some(w));
    assert!(blocks_in(&ops, (&local_dir, None, Some("sub"), None), &table));
}

#[test]
fn remote_action_via_local_symlink_conflicts_with_job_moving_link_or_parent() {
    let d = TestDir::new("opscope-act-remotelink");
    let (home, mnt, other) = (d.dir("home"), d.dir("mnt"), d.dir("other"));
    let unrelated = d.file("home/unrelated.txt", "u");
    let nas_mnt = mnt.canonicalize().unwrap().join("nas");
    let home_nas = home.join("nas");
    symlink(&nas_mnt, &home_nas).unwrap();
    let table = sshfs_table(&[&nas_mnt]);
    for moved in [&home_nas, &home] {
        let mut ops = make_ops();
        let w = copy_work(vec![moved.clone()], other.clone(), true);
        push_job(&mut ops, 1, "move", State::Running, Some(w));
        assert!(blocks_in(&ops, (&home_nas.join("sub"), None, Some("x"), None), &table));
    }
    let mut safe = make_ops();
    let w = copy_work(vec![unrelated], other, true);
    push_job(&mut safe, 2, "move", State::Running, Some(w));
    assert!(!blocks_in(&safe, (&nas_mnt.join("sub"), None, Some("x"), None), &table));
}

#[test]
fn btrfs_bind_alias_blocks_and_disjoint_subvols_stay_allowed() {
    let d = TestDir::new("opscope-btrfs-bind");
    let (tree, sub, child) = (d.dir("tree"), d.dir("tree/subdir"), d.dir("tree/subdir/child"));
    let (alias, achild, home, other) = (
        d.dir("alias"),
        d.dir("alias/child"),
        d.dir("home"),
        d.dir("other"),
    );
    let _a = d.file("alias/child/a", "a");
    let (sc, ac, hc) = (
        sub.canonicalize().unwrap(),
        alias.canonicalize().unwrap(),
        home.canonicalize().unwrap(),
    );
    let _ = (&tree, &child);
    let bind_table = MountTable::parse(&format!(
        "1 0 0:26 / / rw - btrfs /dev/vda rw\n         2 1 0:26 {} {} rw - btrfs /dev/vda rw\n",
        sc.display(),
        ac.display(),
    ));
    let mut ops = make_ops();
    push_job(&mut ops, 1, "copy", State::Running, Some(copy_work(vec![sc], other.clone(), false)));
    assert!(blocks_in(&ops, (&achild, Some(&achild.join("a")), Some("b"), None), &bind_table));

    let subvol_table = MountTable::parse(&format!(
        "1 0 0:26 /@ / rw - btrfs /dev/vda rw\n         2 1 0:27 /@home {} rw - btrfs /dev/vda rw\n",
        hc.display(),
    ));
    assert!(!blocks_in(&ops, (&hc, None, Some("fresh"), None), &subvol_table));
}

#[test]
fn same_remote_export_mounted_twice_conflicts_but_distinct_or_generic_do_not() {
    let d = TestDir::new("opscope-dup-export");
    let (mnt, other) = (d.dir("mnt").canonicalize().unwrap(), d.dir("other"));
    let (nas_a, nas_b, nas_c) = (mnt.join("nas_a"), mnt.join("nas_b"), mnt.join("nas_c"));
    let (none_a, none_b) = (mnt.join("none_a"), mnt.join("none_b"));
    let table = MountTable::parse(&format!(
        "1 0 8:1 / / rw - ext4 /dev/vda rw\n         2 1 0:91 / {} rw - fuse.sshfs host:/export rw\n         3 1 0:92 / {} rw - fuse.sshfs host:/export rw\n         4 1 0:93 / {} rw - fuse.sshfs host:/other rw\n         5 1 0:94 / {} rw - fuse.sshfs none rw\n         6 1 0:95 / {} rw - fuse.sshfs none rw\n",
        nas_a.display(), nas_b.display(), nas_c.display(), none_a.display(), none_b.display(),
    ));
    let mut ops = make_ops();
    push_job(&mut ops, 1, "copy", State::Running, Some(copy_work(vec![nas_a.join("f")], other.clone(), false)));
    assert!(blocks_in(&ops, (&nas_b, None, Some("x"), None), &table));
    assert!(!blocks_in(&ops, (&nas_c, None, Some("x"), None), &table));

    let mut gen_ops = make_ops();
    push_job(&mut gen_ops, 2, "copy", State::Running, Some(copy_work(vec![none_a.join("f")], other, false)));
    assert!(!blocks_in(&gen_ops, (&none_b, None, Some("x"), None), &table));
}

#[test]
fn remote_mount_leaf_is_never_lstated_during_dir_conflict_checks() {
    let d = TestDir::new("opscope-remote-leaf-no-lstat");
    let (home, mnt, other) = (d.dir("home"), d.dir("mnt"), d.dir("other"));
    let gdrive_upper = d.dir("home/Gdrive");
    let home_canon = home.canonicalize().unwrap();
    let gdrive = home_canon.join("gdrive");
    std::fs::write(&gdrive, "x").unwrap();
    // Hard-linked file makes lstat_id(.., true) return Err, which refuses if called.
    std::fs::hard_link(&gdrive, other.join("gdrive_hardlink")).unwrap();
    let nas_mnt = mnt.canonicalize().unwrap().join("nas");
    let home_nas = home_canon.join("nas");
    symlink(&nas_mnt, &home_nas).unwrap();
    let table = MountTable::parse(&format!(
        concat!(
            "1 0 8:1 / / rw - ext4 /dev/vda rw\n",
            "2 1 0:91 / {} rw - fuse.sshfs host1:/gdrive rw\n",
            "3 1 0:92 / {} rw - fuse.sshfs host2:/nas rw\n",
        ),
        gdrive.display(),
        nas_mnt.display(),
    ));
    let mut ops = make_ops();
    let w = copy_work(vec![gdrive], other, false);
    push_job(&mut ops, 1, "copy", State::Running, Some(w));
    assert!(!blocks_in(&ops, (&nas_mnt.join("sub"), None, Some("fresh"), None), &table));
    assert!(!blocks_in(&ops, (&gdrive_upper, None, Some("fresh"), None), &table));
}
