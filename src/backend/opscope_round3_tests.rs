use super::round2_tests::{blocked, check_handoff, copying, omarchy, EXT4};
use super::tests::{copy_work, make_ops, push_job};
use super::*;
use crate::backend::{jobs::State, mountinfo::take_rows_visited, testdir::TestDir};
use std::fmt::Write as _;
use std::os::unix::fs::symlink;

#[test]
fn r3_root_stack_keeps_mounts_attached_to_process_root() {
    let table = MountTable::parse(concat!(
        "1 0 8:1 / / rw - ext4 /dev/vda rw\n",
        "2 1 0:50 / /data rw - nfs4 nas:/x rw\n",
        "3 1 8:1 / / rw - ext4 /dev/vda rw\n",
    ));
    assert!(table.scope_ready());
    assert!(table.is_remote_raw(Path::new("/data/x")));
    let d = TestDir::new("opscope-root-stack");
    let ops = copying(PathBuf::from("/data/project"), d.dir("dst"));
    assert!(blocks_in(&ops, (Path::new("/data/x"), None, Some("fresh"), None), &table));
}

#[test]
fn r3_empty_mount_source_preserves_super_options_and_admission() {
    let d = TestDir::new("opscope-empty-source");
    let tmp = d.dir("tmp");
    let body = format!("{EXT4}2 1 0:42 / {} rw - tmpfs  rw,size=1024k\n", tmp.display());
    let table = MountTable::parse(&body);
    let mount = table.enclosing_raw(&tmp).unwrap();
    assert_eq!(mount.source(), "");
    assert_eq!(mount.super_options(), "rw,size=1024k");
    assert!(table.scope_ready());
    assert!(!blocked(&copying(d.dir("a"), d.dir("dst")), &d.dir("b"), &body));
}

#[test]
fn r3_hfs_bind_coordinates_fold_case() {
    let d = TestDir::new("opscope-hfs");
    let source = d.dir("usb/PARENT/Sub");
    let action = d.dir("bind/inside");
    let ops = copying(source, d.dir("dst"));
    for kind in ["hfsplus", "hfs"] {
        let body = format!(
            "{EXT4}2 1 8:2 / {0}/usb rw - {kind} /dev/vdb rw\n\
             3 1 8:2 /parent/sub {0}/bind rw - {kind} /dev/vdb rw\n",
            d.path().display()
        );
        assert!(blocked(&ops, &action, &body), "{kind}");
        assert!(!blocked(&ops, &action, &body.replace("/parent/sub", "/parent/other")), "{kind}");
    }
}

fn check_remote_descendants(source: bool) {
    let d = TestDir::new("opscope-remote-descendants");
    let disk = d.join("disk");
    let local = d.dir("local");
    for (dev, filesystem) in [
        ("8:17", "fuseblk /dev/sdb1"),
        ("0:90", "nfs4 nas:/disk"),
        ("0:90", "fuse.sshfs nas:/disk"),
    ] {
        let body = format!(
            "{EXT4}2 1 {dev} / {0}/disk rw - {filesystem} rw\n\
             3 2 0:91 / {0}/disk/proj/share rw - fuse.sshfs nas:/media rw\n\
             4 1 0:92 / {0}/second rw - fuse.sshfs nas:/media rw\n\
             5 1 0:93 / {0}/other rw - fuse.sshfs nas:/other rw\n",
            d.path().display()
        );
        walk::set_forbid_probe(Some(disk.clone()));
        for project in [disk.join("proj"), disk.clone()] {
            let ops = if source { copying(project, local.clone()) } else { copying(local.clone(), project) };
            assert!(!blocked(&ops, &d.join("other/sub"), &body), "disjoint export: {filesystem}");
            assert!(!blocked(&ops, &d.dir("unrelated"), &body), "independent local disk: {filesystem}");
            assert!(blocked(&ops, &d.join("second/sub"), &body), "same export: {filesystem}");
        }
        walk::set_forbid_probe(None);
    }
}

#[test]
fn r3_remote_source_covers_visible_nested_mounts() { check_remote_descendants(true); }

#[test]
fn r3_remote_destination_covers_visible_nested_mounts() { check_remote_descendants(false); }

#[test]
fn r3_mkdir_refuses_remote_parent_link_at_handoff() {
    check_handoff("mkdir", Some("fuseblk /dev/sdb1"));
    check_handoff("mkdir", Some("fuse.sshfs nas:/export"));
}

#[test]
fn r3_newfile_refuses_remote_parent_link_at_handoff() {
    check_handoff("newfile", Some("fuseblk /dev/sdb1"));
    check_handoff("newfile", Some("fuse.sshfs nas:/export"));
}

#[test]
fn r3_rename_refuses_remote_parent_link_at_handoff() {
    check_handoff("rename", Some("fuseblk /dev/sdb1"));
    check_handoff("rename", Some("fuse.sshfs nas:/export"));
}

#[test]
fn r3_mount_boundary_folds_only_on_its_parent_filesystem() {
    let d = TestDir::new("opscope-case-boundary");
    let source = d.dir("home/user/a");
    let ops = copying(source, d.dir("dst"));
    for kind in ["vfat", "ntfs3", "exfat", "hfsplus", "hfs"] {
        let body = format!(
            "{}4 1 8:17 / {1}/usb rw - {kind} /dev/sdb1 rw\n\
             5 4 0:27 /@home/user/a {1}/usb/Bind rw - btrfs /dev/vda rw\n\
             6 5 8:15 / {1}/usb/Bind/Inside rw - ext4 /dev/vdc rw\n",
            omarchy(d.path()), d.path().display()
        );
        let table = MountTable::parse(&body);
        for spelling in ["usb/Bind", "usb/bind"] {
            let sub = d.dir(&format!("{spelling}/sub"));
            assert!(blocked(&ops, &sub, &body), "{kind}: {spelling}");
            let crossing = d.join(spelling).join("Inside/child");
            assert_eq!(table.scope_enclosing(&crossing).unwrap().fstype(), "ext4");
            let same_btrfs = d.join(spelling).join("inside/child");
            assert_eq!(table.enclosing_raw(&same_btrfs).unwrap().fstype(), "btrfs");
        }
        assert!(!blocked(&ops, &d.dir("usb/binder/sub"), &body), "{kind}: distinct sibling");
    }
}

fn check_sibling_work(autofs: bool) {
    let d = TestDir::new("opscope-sibling-work");
    let source = d.dir("source");
    let target = d.dir("target");
    let net = source.join("net");
    let mut body = if autofs {
        format!("{EXT4}2 1 0:91 / {}/auto rw - autofs systemd-1 rw\n", source.display())
    } else {
        format!("{EXT4}2 1 0:91 / {} rw - fuse.sshfs nas:/x rw\n", net.display())
    };
    for i in 0..1_000 {
        writeln!(body, "{} 1 8:2 /unpicked{i} {}/unpicked{i} rw - ext4 /dev/vdb rw", i + 3, source.display()).unwrap();
    }
    let action = if autofs { d.dir("beside") } else { net.join("sub") };
    let table = MountTable::parse(&body);
    let mut ops = make_ops();
    let sources = (0..50_000).map(|i| source.join(format!("selected{i}"))).collect();
    push_job(&mut ops, 1, "copy", State::Running, Some(copy_work(sources, target.clone(), false)));
    take_rows_visited();
    walk::PROBES.with(|n| n.set(0));
    assert!(!blocks_in(&ops, (&action, None, Some("fresh"), None), &table));
    let rows = take_rows_visited();
    let probes = walk::PROBES.with(std::cell::Cell::get);
    println!("autofs={autofs}: {rows} mount rows, {probes} probes for 50000 names and 1000 binds");
    if autofs {
        let auto = source.join("auto");
        assert!(blocks_in(&ops, (&auto.join("sub"), None, Some("fresh"), None), &table));
        assert!(blocks_in(&copying(auto, target), (&action, None, Some("fresh"), None), &table));
    } else {
        let hop = source.join("hop");
        symlink(&net, &hop).unwrap();
        assert!(blocks_in(&copying(hop.clone(), target), (&hop.join("sub"), None, Some("fresh"), None), &table));
    }
    assert!(rows <= 52_000 && probes <= 128, "{rows} mount rows, {probes} probes");
}

#[test]
fn r3_remote_sibling_work_is_linear() { check_sibling_work(false); }

#[test]
fn r3_autofs_sibling_work_is_linear() { check_sibling_work(true); }
