use super::*;
use crate::backend::renamecompat::{
    test_fail_hard_link, test_fail_plain_rename, test_fail_renameat2, test_fail_target_stat,
    test_force_fallback, test_rename_mount,
};
use crate::backend::testdir::TestDir;
use std::os::unix::fs::MetadataExt;
use std::sync::mpsc::channel;

#[test]
fn rclone_directory_moves_stage_only_for_copy_fallback_errors() {
    let d = TestDir::new("movebatch-rclone");
    let out = d.dir("out");
    let mut durability = Durability::begin(&out);
    let (tx, _rx) = channel();
    test_rename_mount(Some("fuse.rclone"));
    for (index, (errno, copy)) in [
        (None, false),
        (Some(libc::EINVAL), true),
        (Some(libc::ENOSYS), true),
        (Some(libc::EOPNOTSUPP), true),
        (Some(libc::EXDEV), true),
        (Some(libc::EEXIST), false),
        (Some(libc::EACCES), false),
        (Some(libc::EPERM), false),
        (Some(libc::ENOENT), false),
        (Some(libc::EBUSY), false),
        (Some(libc::ENOTEMPTY), false),
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("folder-{index}");
        let src = d.dir(&name);
        let dst = out.join(&name);
        std::fs::write(src.join("child"), "body").unwrap();
        let inode = src.metadata().unwrap().ino();
        let source = ItemIdentity::inspect(&src).unwrap();
        let mut batch = MoveBatch::new();
        let mut steps = Vec::new();

        test_force_fallback(true);
        if let Some(code) = errno {
            test_fail_plain_rename(code);
        }
        let outcome = land_move(
            super::super::opsreq::TransferItem {
                id: 1,
                index,
                name: &name,
                src: &src,
                dst: &dst,
                source,
            },
            &AtomicBool::new(false),
            &tx,
            &AtomicU64::new(0),
            &mut steps,
            &mut durability,
            &mut batch,
        );

        if copy {
            assert!(matches!(outcome, MoveOutcome::Deferred), "{errno:?}");
            assert!(steps.is_empty());
            assert!(src.join("child").is_file());
            assert_ne!(dst.metadata().unwrap().ino(), inode);
            let (counts, retry) = close_normal(&mut batch, 1, &tx, &mut steps, &mut durability);
            assert_eq!(counts.ok, 1);
            assert!(retry.is_empty());
        } else if let Some(code) = errno {
            let MoveOutcome::Done(Err(error)) = outcome else {
                panic!("plain rename errno {code} must stay an error");
            };
            assert_eq!(error.where_, "rename");
            assert_eq!(
                error.msg,
                crate::error::io_message(&std::io::Error::from_raw_os_error(code))
            );
            assert!(steps.is_empty() && batch.is_empty());
            assert!(src.join("child").is_file() && !dst.exists());
            continue;
        } else {
            assert!(matches!(outcome, MoveOutcome::Done(Ok(()))));
            assert_eq!(dst.metadata().unwrap().ino(), inode);
        }

        assert!(batch.is_empty());
        assert!(!src.exists());
        assert_eq!(std::fs::read_to_string(dst.join("child")).unwrap(), "body");
        assert!(matches!(steps.as_slice(), [Step::Moved { .. }]));
    }
    test_rename_mount(None);
}

#[test]
fn rclone_directory_moves_do_not_stage_after_destination_lookup_fails() {
    let d = TestDir::new("movebatch-rclone-stat");
    let out = d.dir("out");
    let mut durability = Durability::begin(&out);
    let (tx, _rx) = channel();
    let mut batch = MoveBatch::new();
    let mut steps = Vec::new();

    test_rename_mount(Some("fuse.rclone"));
    for code in [libc::EOPNOTSUPP, libc::EINVAL, libc::ENOSYS, libc::EXDEV] {
        let name = format!("folder-{code}");
        let src = d.dir(&name);
        let child = src.join("child");
        std::fs::write(&child, "body").unwrap();
        let dst = out.join(&name);

        test_force_fallback(true);
        test_fail_target_stat(code);
        let outcome = land_move(
            super::super::opsreq::TransferItem {
                id: 1,
                index: 0,
                name: &name,
                src: &src,
                dst: &dst,
                source: ItemIdentity::inspect(&src).unwrap(),
            },
            &AtomicBool::new(false),
            &tx,
            &AtomicU64::new(0),
            &mut steps,
            &mut durability,
            &mut batch,
        );

        let MoveOutcome::Done(Err(error)) = outcome else {
            panic!("destination lookup errno {code} must stop the move");
        };
        assert_eq!(error.where_, "rename");
        assert_eq!(
            error.msg,
            crate::error::io_message(&std::io::Error::from_raw_os_error(code))
        );
        assert!(steps.is_empty() && batch.is_empty());
        assert_eq!(std::fs::read_to_string(child).unwrap(), "body");
        assert_eq!(
            dst.symlink_metadata().unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
    }
    test_rename_mount(None);
}

#[test]
fn mega_file_move_stays_staged_until_batch_confirmation() {
    let d = TestDir::new("movebatch-mega");
    let src = d.file("file", "body");
    let dst = d.join("target");

    test_rename_mount(Some("fuse.megafs"));
    test_fail_renameat2(libc::EINVAL);
    test_fail_hard_link(Some(libc::ENOSYS));
    test_fail_plain_rename(libc::EINVAL);
    assert_file_move_stays_staged(&src, &dst);
    test_rename_mount(None);
}

#[test]
fn webdav_file_move_stays_staged_until_batch_confirmation() {
    let d = TestDir::new("movebatch-webdav");
    d.dir("dav:host=slot");
    let src = d.file("dav:host=slot/file", "body");
    let dst = d.join("target");

    super::super::gvfsroot::with_test_bridge(d.path().to_str().unwrap(), || {
        test_fail_renameat2(libc::EIO);
        assert_file_move_stays_staged(&src, &dst);
    });
}

fn assert_file_move_stays_staged(src: &Path, dst: &Path) {
    let mut durability = Durability::begin(dst.parent().unwrap());
    let (tx, _rx) = channel();
    let mut batch = MoveBatch::new();
    let mut steps = Vec::new();
    let source = ItemIdentity::inspect(src).unwrap();
    let outcome = land_move(
        super::super::opsreq::TransferItem {
            id: 1,
            index: 0,
            name: "file",
            src,
            dst,
            source,
        },
        &AtomicBool::new(false),
        &tx,
        &AtomicU64::new(0),
        &mut steps,
        &mut durability,
        &mut batch,
    );

    assert!(matches!(outcome, MoveOutcome::Deferred));
    assert!(!batch.is_empty());
    assert!(steps.is_empty());
    assert_eq!(std::fs::read_to_string(src).unwrap(), "body");
    assert_eq!(std::fs::read_to_string(dst).unwrap(), "body");
    assert_ne!(src.metadata().unwrap().ino(), dst.metadata().unwrap().ino());

    let (counts, retry) = close_normal(&mut batch, 1, &tx, &mut steps, &mut durability);
    assert_eq!(counts.ok, 1);
    assert!(retry.is_empty() && batch.is_empty());
    assert!(!src.exists());
    assert_eq!(std::fs::read_to_string(dst).unwrap(), "body");
    assert!(matches!(steps.as_slice(), [Step::Moved { .. }]));
}

// The last look at a source on a share fails, and by then somebody else has the name of the copy: no Undo may take that away.
#[test]
fn a_batch_that_stops_at_a_look_leaves_undo_nothing_to_delete() {
    use crate::backend::statx::fresh::fake::{serve, Quirk};
    use crate::backend::{copyread, fsinfo, iomount, mountinfo};
    let _workers = copyread::test_workers();
    let d = TestDir::new("batch-last-look");
    let (share, out) = (d.dir("share"), d.dir("out"));
    let (src, dst) = (d.file("share/note", "mine"), out.join("note"));
    let dev = mountinfo::dev_majmin(src.metadata().unwrap().dev());
    let _mount = iomount::test_hold_body(format!("1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 {dev} / {} rw - fuse.sshfs nas:/ rw\n", d.path().display()));
    let _server = serve(&share, Quirk::Fails);
    let (mut durability, mut batch, mut steps) = (Durability::begin(&out), MoveBatch::new(), Vec::new());
    let (flag, settled) = (AtomicBool::new(false), AtomicU64::new(0));
    let (tx, rx) = channel();
    fsinfo::test_magic(Some(0x65735546));
    let source = ItemIdentity::inspect(&src).unwrap();
    let item = crate::backend::opsreq::TransferItem { id: 1, index: 0, name: "note", src: &src, dst: &dst, source };
    let staged = stage_copy(item, &flag, &tx, &settled, &mut steps, &mut durability, &mut batch);
    fsinfo::test_magic(None);
    assert!(matches!(staged, MoveOutcome::Deferred));
    std::fs::remove_file(&dst).unwrap();
    std::fs::write(&dst, "only").unwrap();
    close_normal(&mut batch, 1, &tx, &mut steps, &mut durability);
    drop(tx);
    let said = rx.iter().find_map(|msg| match msg {
        OpMsg::Item { ok: false, err, .. } => Some(err),
        _ => None,
    });
    assert!(said.as_ref().is_some_and(|said| said.ends_with("; both kept")), "{said:?}");
    assert!(steps.is_empty(), "{steps:?}");
    assert_eq!((std::fs::read_to_string(src).unwrap(), std::fs::read_to_string(dst).unwrap()), ("mine".into(), "only".into()));
}
