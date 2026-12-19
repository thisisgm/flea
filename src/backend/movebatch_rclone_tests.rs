use super::*;
use crate::backend::renamecompat::{
    test_fail_plain_rename, test_force_fallback, test_rename_mount,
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
