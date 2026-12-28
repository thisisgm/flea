use super::round2_tests::{blocked, copying, EXT4};
use super::tests::{copy_work, make_ops, push_job};
use super::*;
use crate::backend::{iomount, jobs::State, jobwork::Work, opsdispatch::do_mkdir, testdir::TestDir};
use flea::bytename::ExactText;
use std::ffi::OsStr;
use std::os::unix::{ffi::OsStrExt, fs::symlink};

#[test]
fn omarchy_top_mount_allows_disjoint_actions() {
    let d = TestDir::new("opscope-omarchy");
    let home = d.dir("home");
    let source = d.dir("home/user/a");
    let beside = d.dir("home/user/b");
    let old = d.file("home/user/b/old", "data");
    let dest = d.dir("dst");
    let top = d.dir("run/omarchy-boot/top");
    let alias = d.dir("run/omarchy-boot/top/@home/user/a/sub");
    let alias_beside = d.dir("run/omarchy-boot/top/@home/user/b");
    let body = format!(
        "1 0 0:26 /@ / rw - btrfs /dev/vda rw\n\
         2 1 0:27 /@home {} rw - btrfs /dev/vda rw\n\
         3 1 0:28 / {} rw - btrfs /dev/vda rw\n",
        home.display(),
        top.display(),
    );
    let _mounts = iomount::test_hold_body(body);
    let mut ops = make_ops();
    push_job(
        &mut ops,
        1,
        "copy",
        State::Running,
        Some(copy_work(vec![source], dest, false)),
    );
    assert!(!blocks_mkdir(&ops, &beside.exact_text(), "fresh", None), "sibling mkdir");
    assert!(!blocks_newfile(&ops, &beside.exact_text(), "fresh.txt"), "sibling newfile");
    assert!(!blocks_rename(&ops, &old.exact_text(), "renamed"), "sibling rename");
    assert!(!blocks_mkdir(&ops, &alias_beside.exact_text(), "fresh", None), "disjoint top view");
    assert!(blocks_mkdir(&ops, &alias.exact_text(), "fresh", None), "same subtree through top");
    let mut reply = Vec::new();
    do_mkdir(&mut reply, &mut ops, &beside.exact_text(), "fresh", None);
    assert!(beside.join("fresh").is_dir());
    do_mkdir(&mut reply, &mut ops, &alias.exact_text(), "fresh", None);
    assert!(!alias.join("fresh").exists());
}

#[test]
fn bind_pairs_protect_sources_targets_and_ancestors() {
    let d = TestDir::new("opscope-bind-pair");
    let real = d.dir("real");
    let alias = d.dir("alias");
    let source = d.dir("real/source");
    let target = d.dir("real/target");
    let source_alias = d.dir("alias/source");
    let target_alias = d.dir("alias/target");
    let other = d.dir("alias/other");
    let table = MountTable::parse(&format!(
        "1 0 8:1 / / rw - ext4 /dev/vda rw\n\
         2 1 8:1 {} {} rw - ext4 /dev/vda rw\n",
        real.display(),
        alias.display(),
    ));
    let mut ops = make_ops();
    push_job(
        &mut ops,
        1,
        "copy",
        State::Running,
        Some(copy_work(vec![source], target, false)),
    );
    for dir in [&source_alias, &target_alias] {
        assert!(blocks_in(&ops, (dir, None, Some("new"), None), &table));
        assert!(blocks_in(&ops, (&alias, Some(dir), Some("moved"), None), &table));
    }
    assert!(blocks_in(&ops, (&alias, None, None, Some("source")), &table));
    assert!(!blocks_in(&ops, (&alias, None, Some("other"), None), &table));
    assert!(!blocks_in(&ops, (&other, None, Some("new"), None), &table));
    let link = d.join("through-link");
    symlink(&source_alias, &link).unwrap();
    assert!(blocks_in(&ops, (&link, None, Some("new"), None), &table));
}

#[test]
fn nested_mount_overrides_the_parent_and_protects_recursive_jobs() {
    let d = TestDir::new("opscope-nested-pair");
    let source = d.dir("real/source");
    let inner = d.dir("real/source/inner");
    let alias = d.dir("alias");
    let nested = d.dir("alias/source/inner/sub");
    let second = d.dir("second");
    let second_child = d.dir("second/sub");
    let dest = d.dir("dest");
    let table = MountTable::parse(&format!(
        "1 0 8:1 / / rw - ext4 /dev/vda rw\n\
         2 1 8:1 {} {} rw - ext4 /dev/vda rw\n\
         3 2 8:2 / {} rw - ext4 /dev/vdb rw\n\
         4 1 8:3 / {} rw - ext4 /dev/vdc rw\n\
         5 1 8:3 / {} rw - ext4 /dev/vdc rw\n",
        d.join("real").display(),
        alias.display(),
        nested.parent().unwrap().display(),
        inner.display(),
        second.display(),
    ));
    let mut ops = make_ops();
    push_job(
        &mut ops,
        1,
        "copy",
        State::Running,
        Some(copy_work(vec![source], dest, false)),
    );
    assert!(!blocks_in(&ops, (&nested, None, Some("new"), None), &table));
    assert!(blocks_in(&ops, (&second_child, None, Some("new"), None), &table));
}

#[test]
fn mount_aliases_preserve_non_utf8_roots_and_suffixes() {
    let d = TestDir::new("opscope-byte-mount");
    let root = d.path().join(OsStr::from_bytes(b"real \xff"));
    let alias = d.path().join(OsStr::from_bytes(b"alias \xfe"));
    let source = root.join(OsStr::from_bytes(b"dir\xfd"));
    let overlap = alias.join(OsStr::from_bytes(b"dir\xfd")).join("child");
    let disjoint = alias.join(OsStr::from_bytes(b"dir\xfc")).join("child");
    for p in [&source, &overlap, &disjoint] {
        std::fs::create_dir_all(p).unwrap();
    }
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/vda rw\n\
         2 1 8:1 {0}/real\\040\\377 {0}/alias\\040\\376 rw - ext4 /dev/vda rw\n",
        d.path().display(),
    );
    let _mounts = iomount::test_hold_body(body);
    let mut ops = make_ops();
    let mut work = copy_work(Vec::new(), d.dir("dest"), false);
    let Work::Transfer { paths, .. } = &mut work else {
        unreachable!();
    };
    paths.push(source.exact_text().into_owned());
    push_job(&mut ops, 1, "copy", State::Running, Some(work));
    assert!(blocks_newfile(&ops, &overlap.exact_text(), "new"));
    assert!(!blocks_newfile(&ops, &disjoint.exact_text(), "new"));
}

#[test]
fn unknown_or_opaque_mount_scopes_are_refused() {
    let d = TestDir::new("opscope-bad-mount");
    let parent = d.dir("parent");
    let mut ops = make_ops();
    push_job(
        &mut ops,
        1,
        "copy",
        State::Running,
        Some(copy_work(vec![d.dir("source")], d.dir("dst"), false)),
    );
    let root = "1 0 8:1 / / rw - ext4 /dev/vda rw\n";
    for body in [
        String::new(),
        format!("2 1 8:1 / {} rw - ext4 /dev/vda rw\n", parent.display()),
        format!("{root}malformed\n"),
        format!("{root}\n"),
        format!("{root}2 1 bad:dev / {} rw - ext4 /dev/vda rw\n", parent.display()),
        format!("{root}2 1 8:1 /bad\\777 {} rw - ext4 /dev/vda rw\n", parent.display()),
        format!("{root}2 1 0:2 /subdir {} rw - overlay overlay rw\n", parent.display()),
        format!("{root}2 1 0:2 / {} rw - fuse.bindfs none rw\n", parent.display()),
    ] {
        let table = MountTable::parse(&body);
        assert!(blocks_in(&ops, (&parent, None, Some("new"), None), &table), "{body:?}");
    }
    iomount::with_mountinfo_failure(|| {
        assert!(blocks_mkdir(&ops, &parent.exact_text(), "new", None));
    });
}

#[test]
fn remote_binds_with_generic_sources_still_share_a_device() {
    let d = TestDir::new("opscope-remote-bind");
    let mount = d.join("mount");
    let alias = d.join("alias");
    let other = d.join("other");
    let table = MountTable::parse(&format!(
        "1 0 8:1 / / rw - ext4 /dev/vda rw\n\
         2 1 0:2 / {} rw - fuse.sshfs none rw\n\
         3 1 0:2 /sub {} rw - fuse.sshfs none rw\n\
         4 1 0:3 / {} rw - fuse.sshfs none rw\n",
        mount.display(),
        alias.display(),
        other.display(),
    ));
    let mut ops = make_ops();
    push_job(
        &mut ops,
        1,
        "copy",
        State::Running,
        Some(copy_work(vec![mount.join("file")], d.dir("dst"), false)),
    );
    assert!(blocks_in(&ops, (&alias, None, Some("new"), None), &table));
    assert!(!blocks_in(&ops, (&other, None, Some("new"), None), &table));
}

#[test]
fn local_view_below_a_remote_mount_checks_nested_aliases_and_overlays() {
    let d = TestDir::new("opscope-remote-view");
    d.dir("tree/view");
    let (tree, other, dst) = (d.dir("tree"), d.dir("other"), d.dir("dst"));
    let nas = d.join("server/nas");
    let action = nas.join("bind/sub");
    let views = [
        ("same disk", "8:1", d.join("backing/a"), d.join("backing/a"), "ext4"),
        ("second disk", "8:2", PathBuf::from("/a"), PathBuf::from("/"), "ext4"),
        ("overlay", "0:95", PathBuf::from("/"), PathBuf::from("/"), "overlay"),
    ];
    walk::set_forbid_probe(Some(nas.clone()));
    for (dev, fs) in [("0:50", "nfs4 nas:/export"), ("0:51", "fuse.sshfs nas:/export"), ("8:17", "fuseblk /dev/sdb1")] {
        for (label, view, bound, nested, kind) in &views {
            let body = format!(
                "{EXT4}2 1 {dev} / {nas} rw - {fs} rw\n\
                 3 2 {view} {} {nas}/bind rw - {kind} view rw\n\
                 4 1 {view} {} {} rw - {kind} view rw\n",
                bound.display(), nested.display(), tree.join("view").display(), nas = nas.display(),
            );
            let label = format!("{fs}: {label}");
            assert!(blocked(&copying(tree.clone(), dst.clone()), &action, &body), "{label}: copy source");
            assert!(blocked(&copying(other.clone(), tree.clone()), &action, &body), "{label}: copy target");
            let unrelated = blocked(&copying(other.clone(), dst.clone()), &action, &body);
            assert_eq!(unrelated, *kind == "overlay", "{label}: unrelated trees");
        }
    }
    walk::set_forbid_probe(None);
}
