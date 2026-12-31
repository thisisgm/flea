// What a copy asks a server once for a request, and in which order a named part closes; counted, never timed.
use super::{parts, quiet, sibling_only};
use crate::backend::collide::remote_tests::AskWatch;
use crate::backend::collide::{tests::owned, Policy};
use crate::backend::copyfile::{copy_seen, landed, test_force_exdev, REFUSE_TIMES};
use crate::backend::iomount::{test_hold_body, BodyGuard};
use crate::backend::movebatch::ForceCopyGuard;
use crate::backend::opsreq::{run_transfer_checked, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{ItemIdentity, Step};
use crate::backend::{durable, fsinfo, mountinfo, tags};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::Arc;

const NFS: i64 = 0x6969;
const VFAT: i64 = 0x4D44;
const EIO: i32 = 5;

struct Faked;
impl Faked {
    fn magic(magic: i64) -> Self {
        fsinfo::test_magic(Some(magic));
        Faked
    }
}
impl Drop for Faked {
    fn drop(&mut self) {
        fsinfo::test_magic(None);
        landed::test_fail_closes(None);
        REFUSE_TIMES.set(false);
        tags::FORCE_UNSUPPORTED.set(false);
        tags::REFUSE_ONE.set(false);
        test_force_exdev(false);
        durable::test_reset();
    }
}

fn files(d: &TestDir, count: usize) -> Vec<PathBuf> {
    d.dir("from");
    (0..count)
        .map(|n| d.file(&format!("from/f{n}.txt"), "body"))
        .collect()
}

// The steps the journal keeps, and how many items landed and failed.
fn copy(srcs: &[PathBuf], to: &Path) -> (Vec<Step>, usize, usize) {
    transfer(false, srcs, to)
}

fn transfer(moving: bool, srcs: &[PathBuf], to: &Path) -> (Vec<Step>, usize, usize) {
    let (tx, rx) = channel();
    let named: Vec<&Path> = srcs.iter().map(PathBuf::as_path).collect();
    run_transfer_checked(
        1,
        moving,
        owned(&named),
        to.to_path_buf(),
        Arc::new(AtomicBool::new(false)),
        tx,
        TransferChecks {
            selection: None,
            destination: None,
            collision: Policy::default(),
        },
    );
    rx.iter()
        .find_map(|m| match m {
            OpMsg::TransferDone {
                entry, ok, failed, ..
            } => Some((entry.steps, ok, failed)),
            _ => None,
        })
        .expect("the copy answers")
}

fn looks_at_the_file_system(count: usize, durable: bool) -> usize {
    let d = TestDir::new("server-looks");
    let (srcs, to) = (files(&d, count), d.dir("to"));
    if durable {
        durable::test_mark_durable(&to);
    }
    fsinfo::test_reset_statfs();
    assert_eq!(copy(&srcs, &to).1, count);
    fsinfo::statfs_calls()
}

#[test]
fn files_of_one_request_share_one_look_at_a_server_and_a_stick_is_asked_each_time() {
    let _workers = crate::backend::copyread::test_workers();
    let looks = looks_at_the_file_system;
    let _nfs = Faked::magic(NFS);
    for durable in [false, true] {
        assert_eq!(looks(3, durable), looks(9, durable));
    }
    let _stick = Faked::magic(VFAT);
    assert!(looks(9, true) >= looks(3, true) + 6);
}

// The source folder reads as a mount of this type. One network magic stands for them all, since FUSE counts as a server only on a device without a major.
fn mounted(d: &TestDir, fstype: &str) -> (Faked, BodyGuard) {
    let from = d.dir("from");
    let dev = mountinfo::dev_majmin(from.symlink_metadata().unwrap().dev());
    let body = format!(
        "1 0 0:0 / / rw - ext4 /dev/a rw\n30 1 {dev} / {} rw - {fstype} source rw\n",
        from.display()
    );
    mountinfo::test_reset();
    tags::COPIES.set(0);
    (Faked::magic(NFS), test_hold_body(body))
}

#[test]
fn a_server_that_refuses_a_time_is_asked_once() {
    let _workers = crate::backend::copyread::test_workers();
    for (magic, asked) in [(NFS, 1), (0xEF53, 4)] {
        let _fs = Faked::magic(magic);
        let d = TestDir::new("server-refuses");
        let (srcs, to) = (files(&d, 4), d.dir("to"));
        REFUSE_TIMES.set(true);
        durable::test_reset();
        assert_eq!(copy(&srcs, &to).1, 4);
        let times = durable::test_order();
        let times = times.iter().filter(|step| *step == "mtime-dest").count();
        assert_eq!(times, asked, "{magic:x}");
    }
}

// Each case is a mount type, the tag reads four refusing files cost and the mount lookups they share.
#[test]
fn only_a_mount_type_without_tags_is_asked_for_them_once() {
    let _workers = crate::backend::copyread::test_workers();
    let _copied = ForceCopyGuard::hold();
    for (fstype, asked) in [
        ("fuse.gvfsd-fuse", 1),
        ("fuse.sshfs", 1),
        ("fuse.mergerfs", 4),
        ("nfs4", 4),
        ("cifs", 4),
    ] {
        for moving in [false, true] {
            let d = TestDir::new("server-untagged");
            let (srcs, to) = (files(&d, 4), d.dir("to"));
            let _mount = mounted(&d, fstype);
            tags::FORCE_UNSUPPORTED.set(true);
            assert_eq!(transfer(moving, &srcs, &to).1, 4);
            let cost = (tags::COPIES.get(), mountinfo::test_device_lookups());
            assert_eq!(cost, (asked, 1), "{fstype} moving={moving}");
        }
    }
}

#[test]
fn a_mount_the_table_does_not_name_is_asked_for_every_file() {
    let _workers = crate::backend::copyread::test_workers();
    let d = TestDir::new("server-unknown");
    let (srcs, to) = (files(&d, 4), d.dir("to"));
    let _fs = Faked::magic(NFS);
    let _table = test_hold_body("1 0 0:0 / / rw - fuse.sshfs source rw\n".to_string());
    tags::FORCE_UNSUPPORTED.set(true);
    tags::COPIES.set(0);
    assert_eq!(copy(&srcs, &to).1, 4);
    assert_eq!(tags::COPIES.get(), 4);
}

// A pool or a share over two disks refuses tags for a file on one and keeps them for a file on the other.
#[test]
fn a_file_after_one_that_refuses_tags_keeps_its_own_in_a_copy_and_in_a_move() {
    let _workers = crate::backend::copyread::test_workers();
    let _copied = ForceCopyGuard::hold();
    let mut lost = Vec::new();
    for fstype in ["fuse.mergerfs", "nfs4", "cifs"] {
        for (moving, folder) in [(false, false), (true, false), (false, true), (true, true)] {
            let d = TestDir::new("server-pooled");
            let (srcs, to) = (files(&d, 2), d.dir("to"));
            for src in &srcs {
                tags::write_names(src, &["Red".to_string()]).unwrap();
            }
            let _mount = mounted(&d, fstype);
            test_force_exdev(true);
            tags::REFUSE_ONE.set(true);
            let (items, landed) = if folder {
                (vec![d.join("from")], to.join("from"))
            } else {
                (srcs.clone(), to.clone())
            };
            assert_eq!(transfer(moving, &items, &to).1, items.len());
            let mut kept: Vec<_> = ["f0.txt", "f1.txt"]
                .map(|name| tags::read(&landed.join(name)).unwrap())
                .into();
            // A folder is walked in its own order, so there only the count of tagged files is certain.
            if folder {
                kept.sort();
            }
            let case = format!("{fstype} moving={moving} folder={folder}");
            assert_eq!(srcs[1].exists(), !moving, "{case}");
            if kept != [vec![], vec!["Red".to_string()]] {
                lost.push(case);
            }
        }
    }
    assert!(lost.is_empty(), "{lost:#?}");
}

// On NFS an open file whose part name goes stays behind as .nfs, so the part closes while only the part name exists.
#[test]
fn a_named_part_that_fails_to_close_never_takes_the_name() {
    let _seams = sibling_only();
    let _fs = Faked;
    let d = TestDir::new("server-close");
    let (srcs, to) = (files(&d, 2), d.dir("to"));
    landed::test_fail_closes(Some(EIO));
    let (steps, ok, failed) = copy(&srcs, &to);
    assert_eq!((steps.len(), ok, failed), (0, 0, 2));
    assert!(!to.join("f0.txt").exists() && !to.join("f1.txt").exists());
    assert!(parts(&to).is_empty());
}

#[test]
fn the_look_that_proves_a_file_whole_is_the_one_undo_keeps() {
    let d = TestDir::new("server-journal");
    let (srcs, to) = (files(&d, 3), d.dir("to"));
    let watch = AskWatch::on(&to);
    let (steps, ok, _) = copy(&srcs, &to);
    assert_eq!((ok, watch.counts().0), (3, 0));
    for (n, step) in steps.iter().enumerate() {
        let Step::Copied { to: at, created, .. } = step else {
            panic!("a copied step")
        };
        assert_eq!(*at, to.join(format!("f{n}.txt")));
        assert_eq!(*created, ItemIdentity::inspect(at).unwrap());
    }
}

// The request looked at the source once; its open still refuses what took the name since.
#[test]
fn a_file_that_became_a_link_after_that_look_is_refused() {
    let d = TestDir::new("server-swapped");
    let (srcs, to) = (files(&d, 1), d.dir("to"));
    let link = d.join("link.txt");
    std::os::unix::fs::symlink(&srcs[0], &link).unwrap();
    let flag = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    let dst = to.join("link.txt");
    copy_seen(&link, &dst, &mut quiet(&flag, &mut sink), Some(4)).expect_err("a link");
    assert!(dst.symlink_metadata().is_err());
}
