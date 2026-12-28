use super::tests::{copy_work, make_ops, push_job};
use super::*;
use crate::backend::{iomount, jobs::State, opsdispatch, testdir::TestDir};
use flea::bytename::ExactText;
use std::cell::{Cell, RefCell};
use std::os::unix::fs::symlink;

pub(super) const EXT4: &str = "1 0 8:1 / / rw - ext4 /dev/vda rw\n";

pub(super) fn copying(source: PathBuf, target: PathBuf) -> Ops {
    let mut ops = make_ops();
    push_job(&mut ops, 1, "copy", State::Running, Some(copy_work(vec![source], target, false)));
    ops
}

pub(super) fn blocked(ops: &Ops, path: &Path, body: &str) -> bool {
    blocks_in(ops, (path, None, Some("fresh"), None), &MountTable::parse(body))
}

pub(super) fn omarchy(root: &Path) -> String {
    format!(
        "1 0 0:26 /@ / rw - btrfs /dev/vda rw\n\
         2 1 0:27 /@home {0}/home rw - btrfs /dev/vda rw\n\
         3 1 0:28 / {0}/run/omarchy-boot/top rw - btrfs /dev/vda rw\n",
        root.display(),
    )
}

fn check_pseudo_root(kind: &str, root: &str, dev: &str) {
    for btrfs in [false, true] {
        let d = TestDir::new("opscope-pseudo");
        d.dir("run/omarchy-boot/top");
        let a = d.dir("home/user/a");
        let b = d.dir("home/user/b");
        let old = d.file("home/user/b/old", "data");
        let pseudo = d.dir("pseudo");
        let mut body = if btrfs { omarchy(d.path()) } else { EXT4.to_owned() };
        body.push_str(&format!("4 1 {dev} {root} {} rw - {kind} {kind} rw\n", pseudo.display()));
        let _mounts = iomount::test_hold_body(body);
        let ops = copying(a, d.dir("dst"));
        assert!(!blocks_mkdir(&ops, &b.exact_text(), "fresh", None), "{kind}: sibling mkdir");
        assert!(!blocks_newfile(&ops, &b.exact_text(), "file"), "{kind}: sibling newfile");
        assert!(!blocks_rename(&ops, &old.exact_text(), "renamed"), "{kind}: sibling rename");
        assert!(blocks_newfile(&ops, &pseudo.exact_text(), "file"), "{kind}: opaque root");
    }
}

#[test]
fn r2_nsfs_roots_stay_local_to_their_mount() {
    check_pseudo_root("nsfs", "net:[4026532368]", "0:4");
    check_pseudo_root("nsfs", "mnt:[4026532998]", "0:4");
}

#[test]
fn r2_cgroup_namespace_roots_stay_local_to_their_mount() {
    check_pseudo_root("cgroup2", "/../../../../../../../..", "0:26");
}

#[test]
fn r2_gvfs_shares_have_separate_scopes() {
    let d = TestDir::new("opscope-gvfs-shares");
    let gvfs = Path::new("/run/user/1000/gvfs");
    let smb = gvfs.join("smb-share:server=a,share=x");
    let sftp = gvfs.join("sftp:host=b");
    let body = format!("{EXT4}2 1 0:91 / {} rw - fuse.gvfsd-fuse gvfsd-fuse rw\n", gvfs.display());
    let ops = copying(smb.join("source"), d.dir("dst"));
    assert!(blocked(&ops, &smb.join("docs"), &body));
    assert!(!blocked(&ops, &sftp.join("docs"), &body));
}

#[test]
fn r2_block_fuse_stays_independent_of_local_disks() {
    let d = TestDir::new("opscope-fuseblk");
    let disk = d.dir("disk");
    let local = d.dir("home/user/a");
    let beside = d.dir("home/user/b");
    let target = d.dir("target");
    d.dir("run/omarchy-boot/top");
    for base in [EXT4.to_owned(), omarchy(d.path())] {
        let body = format!("{base}4 1 8:17 / {} rw - fuseblk /dev/sdb1 rw\n", disk.display());
        let ops = copying(disk.join("project"), target.clone());
        assert!(!blocked(&ops, &beside, &body));
        let ops = copying(local.clone(), target.clone());
        assert!(!blocked(&ops, &disk.join("project"), &body));
        let bindfs = body.replace("fuseblk /dev/sdb1", "fuse.bindfs none");
        assert!(blocked(&ops, &disk.join("project"), &bindfs));
    }
}

#[test]
fn r2_nested_remote_binds_conflict_for_sources_and_targets() {
    let d = TestDir::new("opscope-nested-remote");
    let a = d.dir("home/user/a");
    let top = d.dir("run/omarchy-boot/top");
    let share = a.join("share");
    let second = d.join("second");
    let other = d.join("other");
    let body = format!(
        "{}4 2 0:91 / {} rw - fuse.sshfs host:/export rw\n\
         5 1 0:91 / {} rw - fuse.sshfs host:/export rw\n\
         6 1 0:92 / {} rw - fuse.sshfs host:/other rw\n",
        omarchy(d.path()), share.display(), second.display(), other.display(),
    );
    assert!(top.is_dir());
    for (source, dest) in [(a.clone(), d.dir("dst")), (d.dir("other-source"), a)] {
        let ops = copying(source, dest);
        assert!(!blocked(&ops, &other.join("sub"), &body), "disjoint export");
        assert!(blocked(&ops, &second.join("sub"), &body), "same export");
    }
}

#[test]
fn r2_nested_opaque_fuse_refuses_possible_backing_writes() {
    let d = TestDir::new("opscope-nested-fuse");
    let a = d.dir("a");
    let b = d.dir("backing");
    let dest = d.dir("dst");
    let share = a.join("share");
    let body = format!("{EXT4}2 1 0:91 / {} rw - fuse.bindfs {} rw\n", share.display(), b.display());
    assert!(blocked(&copying(a.clone(), dest.clone()), &b, &body));
    assert!(blocked(&copying(dest, a), &b, &body));
}

#[test]
fn r2_full_overlay_conflicts_across_backing_views() {
    let d = TestDir::new("opscope-overlay");
    let upper = d.dir("upper/project");
    let merged = d.dir("merged/project");
    let dst = d.dir("dst");
    let body = format!(
        "{EXT4}2 1 0:95 / {0}/merged rw - overlay overlay rw,lowerdir={0}/lower,upperdir={0}/upper,workdir={0}/work\n",
        d.path().display(),
    );
    assert!(blocked(&copying(upper.clone(), dst.clone()), &merged, &body));
    assert!(blocked(&copying(merged.clone(), dst), &upper, &body));
    let inside = d.dir("merged/other");
    let other = d.dir("merged/target");
    assert!(!blocked(&copying(inside, other), &merged, &body));
}

fn covered_fixture(parent: u32) -> (TestDir, PathBuf, Ops, String) {
    let d = TestDir::new("opscope-covered");
    let a = d.dir("home/user/a");
    let sub = d.dir("view/sub");
    d.dir("run/omarchy-boot/top");
    let body = format!(
        "{}4 {} 8:9 / {}/view/sub rw - ext4 /dev/vdb rw\n\
         5 1 0:27 /@home/user/a {}/view rw - btrfs /dev/vda rw\n",
        omarchy(d.path()), parent, d.path().display(), d.path().display(),
    );
    let ops = copying(a, d.dir("dst"));
    (d, sub, ops, body)
}

#[test]
fn r2_covered_mounts_follow_parent_ids() {
    let (_d, sub, ops, body) = covered_fixture(1);
    assert!(blocked(&ops, &sub, &body));
    assert!(!blocked(&ops, &sub, &body.replace("4 1 8:9", "4 5 8:9")));
}

#[test]
fn r2_missing_nonroot_mount_parent_fails_closed() {
    let (_d, sub, ops, body) = covered_fixture(987);
    assert!(blocked(&ops, &sub, &body));
}

#[test]
fn r2_alias_spelled_jobs_cover_nested_mounts() {
    let d = TestDir::new("opscope-alias-nested");
    let alias = d.dir("run/omarchy-boot/top/@home/user/a");
    let nested = d.dir("home/user/a/sub");
    let second = d.dir("second/inside");
    let unrelated = d.dir("unrelated");
    let dst = d.dir("dst");
    let body = format!(
        "{}4 2 8:2 / {} rw - ext4 /dev/vdb rw\n\
         5 1 8:2 / {} rw - ext4 /dev/vdb rw\n",
        omarchy(d.path()), nested.display(), second.parent().unwrap().display(),
    );
    for ops in [copying(alias.clone(), dst.clone()), copying(dst.clone(), alias)] {
        assert!(!blocked(&ops, &unrelated, &body));
        assert!(blocked(&ops, &second, &body));
    }
}

#[test]
fn r2_case_insensitive_bind_coordinates_conflict() {
    let d = TestDir::new("opscope-case-coordinates");
    let source = d.dir("usb/PARENT/Sub");
    let sub = d.dir("bind/inside");
    let dest = d.dir("dst");
    for kind in ["vfat", "ntfs3"] {
        let body = format!(
            "{EXT4}2 1 8:2 / {0}/usb rw - {kind} /dev/vdb rw\n\
             3 1 8:2 /parent/sub {0}/bind rw - {kind} /dev/vdb rw\n",
            d.path().display(),
        );
        let ops = copying(source.clone(), dest.clone());
        assert!(blocked(&ops, &sub, &body), "{kind}");
        assert!(!blocked(&ops, &sub, &body.replace("/parent/sub", "/parent/other")), "{kind}");
    }
}

#[test]
fn r2_case_insensitive_selected_branches_cover_nested_mounts() {
    let d = TestDir::new("opscope-case-nested");
    let usb = d.dir("usb");
    let scope = usb.join("Sub");
    let second = d.dir("second/inside");
    let body = format!(
        "{EXT4}2 1 8:2 / {0}/usb rw - ntfs3 /dev/vdb rw\n\
         3 2 8:3 / {0}/usb/sub/inner rw - ext4 /dev/vdc rw\n\
         4 1 8:3 / {0}/second rw - ext4 /dev/vdc rw\n",
        d.path().display(),
    );
    let dst = d.dir("dst");
    assert!(blocked(&copying(scope, dst.clone()), &second, &body));
    assert!(!blocked(&copying(usb.join("sibling"), dst), &second, &body));
}

thread_local! {
    static HANDOFF: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
    static BRANCH_WORK: Cell<usize> = const { Cell::new(0) };
}

pub(in crate::backend::opsdispatch) fn handoff() {
    if let Some(swap) = HANDOFF.with(|slot| slot.take()) {
        swap();
    }
}

// Runs once, between the gate's answer and the write it admitted.
pub(super) fn at_handoff(swap: impl FnOnce() + 'static) {
    HANDOFF.with(|slot| slot.replace(Some(Box::new(swap))));
}

pub(super) fn branch_work() {
    BRANCH_WORK.with(|n| n.set(n.get() + 1));
}

pub(super) fn check_handoff(op: &str, remote: Option<&str>) {
    let d = TestDir::new("opscope-handoff");
    let a = d.dir("home/user/a");
    let beside = if remote.is_some() { "disk/b" } else { "home/user/b" };
    let b = d.dir(beside);
    let a_old = d.file("home/user/a/old", "job data");
    let b_old = d.file(&format!("{beside}/old"), "other data");
    let current = d.join("current");
    let replacement = d.join("next");
    symlink(&b, &current).unwrap();
    symlink(&a, &replacement).unwrap();
    let name = current.clone();
    at_handoff(move || std::fs::rename(replacement, name).unwrap());
    let mut body = omarchy(d.path());
    if let Some(row) = remote {
        let disk = d.join("disk");
        body.push_str(&format!("4 1 8:17 / {} rw - {row} rw\n", disk.display()));
        walk::set_forbid_probe(Some(disk));
    }
    let _mounts = iomount::test_hold_body(body);
    let mut ops = copying(a.clone(), d.dir("dst"));
    if remote.is_some() {
        assert!(!blocks_newfile(&ops, &b.exact_text(), "fresh"), "direct remote parent");
    }
    let mut reply = Vec::new();
    match op {
        "mkdir" => { opsdispatch::do_mkdir(&mut reply, &mut ops, &current.exact_text(), "fresh", None); }
        "newfile" => { opsdispatch::do_newfile(&mut reply, &mut ops, &current.exact_text(), "fresh", 11); }
        "rename" => { crate::backend::renamework::test_request(&mut reply, &mut ops, |reply, ops| {
            opsdispatch::do_rename(reply, ops, &current.join("old").exact_text(), "fresh")
        }); }
        _ => unreachable!(),
    }
    walk::set_forbid_probe(None);
    let admitted = HANDOFF.with(|slot| slot.take().is_none());
    assert!(!a.join("fresh").exists(), "{op} changed the job tree");
    assert_eq!(std::fs::read_to_string(a_old).unwrap(), "job data");
    if remote.is_some() {
        assert!(!admitted, "{op} must refuse the remote link before handoff");
        assert_eq!(current.canonicalize().unwrap(), b);
    } else {
        assert!(admitted, "gate must admit the checked local parent");
        assert_eq!(current.canonicalize().unwrap(), a);
    }
    assert!(!b.join("fresh").exists(), "{op} should refuse a changed parent");
    assert_eq!(std::fs::read_to_string(b_old).unwrap(), "other data");
    assert!(!String::from_utf8(reply).unwrap().contains(r#""ok":true"#));
}

#[test]
fn r2_mkdir_refuses_a_parent_swap_after_admission() { check_handoff("mkdir", None); }

#[test]
fn r2_newfile_refuses_a_parent_swap_after_admission() { check_handoff("newfile", None); }

#[test]
fn r2_rename_refuses_a_parent_swap_after_admission() { check_handoff("rename", None); }

#[test]
fn r2_nested_mount_branch_work_is_linear() {
    use std::fmt::Write as _;

    let d = TestDir::new("opscope-many-mounts");
    let source = d.dir("source");
    let target = d.dir("target");
    let action = d.dir("alias/inside");
    let mut body = format!("{EXT4}2 1 8:2 / {}/alias rw - ext4 /dev/vdb rw\n", d.path().display());
    for i in 0..1000 {
        writeln!(body, "{} 1 8:2 / {}/unpicked{i} rw - ext4 /dev/vdb rw", i + 3, source.display()).unwrap();
    }
    let mut ops = make_ops();
    let sources = (0..50_000).map(|i| source.join(format!("selected{i}"))).collect();
    push_job(&mut ops, 1, "copy", State::Running, Some(copy_work(sources, target, false)));
    BRANCH_WORK.with(|n| n.set(0));
    assert!(!blocked(&ops, &action, &body));
    let work = BRANCH_WORK.with(Cell::get);
    println!("{work} branch operations for 50000 sources and 1000 binds");
    assert!((1..=52_000).contains(&work), "{work} branch operations for 50000 sources and 1000 binds");
}

#[test]
fn valid_namespace_roots_accept_disjoint_writes() {
    let d = TestDir::new("opscope-namespace-root");
    let source = d.dir("source");
    let other = d.dir("other");
    let target = d.dir("target");
    let ops = copying(source, target);
    for parent in [1, 777] {
        let body = EXT4.replace("1 0 8:1", &format!("1 {parent} 8:1"));
        assert!(!blocked(&ops, &other, &body), "{body}");
    }
}

#[test]
fn stable_admitted_writes_report_the_requested_paths() {
    let d = TestDir::new("opscope-stable-parent");
    let source = d.dir("home/user/a");
    let beside = d.dir("home/user/b");
    let current = d.join("current");
    symlink(&beside, &current).unwrap();
    d.file("home/user/b/old", "untouched bytes");
    let _mounts = iomount::test_hold_body(omarchy(d.path()));
    let mut ops = copying(source, d.dir("dst"));
    let mut reply = Vec::new();

    opsdispatch::do_mkdir(&mut reply, &mut ops, &current.exact_text(), "", Some("New Folder"));
    assert!(beside.join("New Folder").is_dir());
    opsdispatch::do_newfile(&mut reply, &mut ops, &current.exact_text(), "new", 11);
    assert!(beside.join("new").is_file());
    crate::backend::renamework::test_request(&mut reply, &mut ops, |reply, ops| {
        opsdispatch::do_rename(reply, ops, &current.join("old").exact_text(), "moved")
    });
    assert_eq!(std::fs::read_to_string(beside.join("moved")).unwrap(), "untouched bytes");
    assert!(!beside.join("old").exists());

    let reply = String::from_utf8(reply).unwrap();
    for name in ["New Folder", "new", "moved"] {
        assert!(reply.contains(current.join(name).exact_text().as_ref()), "{reply}");
    }
    assert!(!reply.contains("/proc/self/fd/"), "{reply}");
}
