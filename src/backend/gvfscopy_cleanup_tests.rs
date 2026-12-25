use super::super::super::super::gio::test_set_remove_timeout;
use super::super::super::up::{test_parent_is_gone, test_set_parent_stat_delay};
use super::super::super::test_set_min_bytes;
use super::{plain_progress, run_review_child};
use crate::backend::collide::{cancelled, cancelled_without_failed_restore, MTP_LEFTOVER};
use crate::backend::copyfile::copy_any;
use crate::backend::copystage::PREFIX;
use crate::backend::iomount;
use crate::backend::movebatch::ForceCopyGuard;
use crate::backend::opsreq::{run_transfer, OpMsg};
use std::env;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct ParentDelayGuard;
impl Drop for ParentDelayGuard {
    fn drop(&mut self) {
        test_set_parent_stat_delay(None);
        test_set_remove_timeout(None);
    }
}

fn collect_transfer_result(rx: std::sync::mpsc::Receiver<OpMsg>) -> (String, usize, usize, usize) {
    let mut item_err = None;
    let mut done = None;
    for msg in rx {
        match msg {
            OpMsg::Item { ok, err, .. } => {
                assert!(!ok, "expected failed item, got ok");
                item_err = Some(err);
            }
            OpMsg::TransferDone { ok, failed, entry, .. } => {
                done = Some((ok, failed, entry.steps.len()));
            }
            _ => {}
        }
    }
    let (ok, failed, steps) = done.expect("TransferDone message");
    (item_err.expect("Item error message"), ok, failed, steps)
}

#[test]
fn b5_copy_transfer_keeps_error_and_leftover_when_partial_stat_fails() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!("{module}::b5_copy_transfer_keeps_error_and_leftover_when_partial_stat_fails");
    run_review_child(&full, "b5cp", "fail_unmount", "ok", |root| {
        test_set_min_bytes(Some(1));
        let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/copy_drop");
        let local_dir = root.join("local");
        fs::create_dir_all(&remote_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let src = local_dir.join("big.bin");
        fs::write(&src, b"payload-for-transferitem-drop").unwrap();

        let (tx, rx) = channel();
        run_transfer(
            1,
            false,
            vec![src.to_string_lossy().into_owned()],
            remote_dir,
            Arc::new(AtomicBool::new(false)),
            tx,
        );
        let (err, ok, failed, steps) = collect_transfer_result(rx);
        assert_eq!((ok, failed, steps), (0, 1, 0));
        assert!(err.contains("Connection reset by peer"), "copy error lost: {err:?}");
        assert!(err.contains(MTP_LEFTOVER) && err.contains(PREFIX), "leftover warning lost: {err:?}");
        assert!(err.contains("undo cannot remove the partial copy of "), "unjournaled note missing: {err:?}");
    });
}

#[test]
fn b5_move_batch_keeps_error_and_leftover_when_partial_stat_fails() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!("{module}::b5_move_batch_keeps_error_and_leftover_when_partial_stat_fails");
    run_review_child(&full, "b5mv", "fail_unmount", "ok", |root| {
        test_set_min_bytes(Some(1));
        let _force = ForceCopyGuard::hold();
        let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/move_drop");
        let local_dir = root.join("local");
        fs::create_dir_all(&remote_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let src = local_dir.join("move.bin");
        fs::write(&src, b"payload-for-movebatch-drop").unwrap();

        let (tx, rx) = channel();
        run_transfer(
            2,
            true,
            vec![src.to_string_lossy().into_owned()],
            remote_dir,
            Arc::new(AtomicBool::new(false)),
            tx,
        );
        let (err, ok, failed, steps) = collect_transfer_result(rx);
        assert_eq!((ok, failed, steps), (0, 1, 0));
        assert!(err.contains("Connection reset by peer"), "move error lost: {err:?}");
        assert!(err.contains(MTP_LEFTOVER) && err.contains(PREFIX), "leftover warning lost: {err:?}");
        assert!(err.contains("undo cannot remove the partial copy of "), "unjournaled note missing: {err:?}");
        assert!(src.exists(), "source must remain after failed move");
    });
}

#[test]
fn b6_hanging_parent_stat_bounds_check_and_cancel_cleanup() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!("{module}::b6_hanging_parent_stat_bounds_check_and_cancel_cleanup");
    run_review_child(&full, "b6", "cancel_drop", "timeout", |root| {
        test_set_min_bytes(Some(1));
        let _guard = ParentDelayGuard;
        test_set_remove_timeout(Some(Duration::from_millis(80)));
        test_set_parent_stat_delay(Some(Duration::from_secs(5)));

        // 1. Direct check_parent_state bounds a hanging share stat and treats timeout as Gone.
        let dir1 = root.join("gvfs/sftp:host=127.0.0.1,port=22221,user=gm/stat_hang");
        fs::create_dir_all(&dir1).unwrap();
        let meta1 = fs::metadata(&dir1).unwrap();
        iomount::test_reset();
        let t0 = Instant::now();
        assert!(test_parent_is_gone(&dir1, (meta1.dev(), meta1.ino())));
        assert!(t0.elapsed() < Duration::from_secs(1), "check_parent_state hung: {:?}", t0.elapsed());
        assert!(iomount::test_calls() > 0, "check_parent_state must run through iomount");

        // 2. End-to-end cancel cleanup returns promptly when share stat hangs on a silent server.
        let dir2 = root.join("gvfs/sftp:host=127.0.0.1,port=22223,user=gm/cancel_hang");
        let local_dir = root.join("local");
        fs::create_dir_all(&dir2).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let src = local_dir.join("hang.bin");
        fs::write(&src, b"payload-for-cancel-hang").unwrap();

        let cancel_flag = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel_flag);
        let ready = root.join("ready");
        let (tx_at, rx_at) = channel();
        let waiter = std::thread::spawn(move || {
            for _ in 0..200 {
                if ready.exists() {
                    let _ = tx_at.send(Instant::now());
                    flag.store(true, Ordering::Relaxed);
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        iomount::test_reset();
        let mut sink = |_: u64, _: u64| {};
        let mut p = plain_progress(&cancel_flag, &mut sink);
        let err = copy_any(&src, &dir2.join("hang.bin"), &mut p).unwrap_err();
        waiter.join().unwrap();
        let cancel_elapsed = rx_at.recv().unwrap().elapsed();
        assert!(cancel_elapsed < Duration::from_secs(1), "cancel cleanup hung: {cancel_elapsed:?}");
        assert!(iomount::test_calls() > 0, "cancel cleanup must bound share stat via iomount");
        assert!(cancelled(&err.msg), "must stay cancelled: {err:?}");
        assert!(cancelled_without_failed_restore(&err.msg), "{err:?}");
        assert!(err.msg.contains(MTP_LEFTOVER) && err.msg.contains(PREFIX), "{err:?}");
        assert!(p.partial.is_none());

        // 3. Error upload on a silent share through run_transfer finishes promptly and keeps error + leftover.
        unsafe { env::set_var("REVIEW_GIO_MODE", "fail_drop") };
        let dir3 = root.join("gvfs/sftp:host=127.0.0.1,port=22224,user=gm/err_hang");
        fs::create_dir_all(&dir3).unwrap();
        let t2 = Instant::now();
        let (tx, rx) = channel();
        run_transfer(
            3,
            false,
            vec![src.to_string_lossy().into_owned()],
            dir3,
            Arc::new(AtomicBool::new(false)),
            tx,
        );
        let err_elapsed = t2.elapsed();
        let (err3, ok3, failed3, steps3) = collect_transfer_result(rx);
        assert!(err_elapsed < Duration::from_secs(1), "error transfer hung: {err_elapsed:?}");
        assert_eq!((ok3, failed3, steps3), (0, 1, 0));
        assert!(err3.contains("Connection reset by peer"), "{err3:?}");
        assert!(err3.contains(MTP_LEFTOVER) && err3.contains(PREFIX), "{err3:?}");
        assert!(err3.contains("undo cannot remove the partial copy of "), "{err3:?}");
    });
}
