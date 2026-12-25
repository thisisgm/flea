use super::super::super::super::gio::test_set_remove_timeout;
use super::super::super::{test_set_min_bytes, test_take_spawns};
use super::{plain_progress, run_review_child};
use crate::backend::collide::{cancelled, cancelled_without_failed_restore, MTP_LEFTOVER};
use crate::backend::copyfile::copy_any;
use crate::backend::copystage::PREFIX;
use crate::backend::menu_actions::Selected;
use crate::backend::opsreq::destdir::DestDir;
use std::env;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn b4_upload_into_held_destdir_rejects_swapped_folder() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!("{module}::b4_upload_into_held_destdir_rejects_swapped_folder");
    run_review_child(&full, "b4", "ok", "ok", |root| {
        test_set_min_bytes(Some(1));
        let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/shown");
        let local_dir = root.join("local");
        fs::create_dir_all(&remote_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let src = local_dir.join("doc.bin");
        fs::write(&src, b"held-destination-check").unwrap();

        // Paste into the folder on screen: DestDir sets at == named == /proc/self/fd/N/doc.bin.
        let meta = fs::metadata(&remote_dir).unwrap();
        let held = DestDir::open(Selected::opened(
            &remote_dir.to_string_lossy(),
            (meta.dev(), meta.ino()),
        ))
        .unwrap();
        let moved_away = remote_dir.with_file_name("shown_moved");
        fs::rename(&remote_dir, &moved_away).unwrap();
        fs::create_dir(&remote_dir).unwrap();

        let _ = test_take_spawns();
        let cancel = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| {};
        let mut p = plain_progress(&cancel, &mut sink);
        let err = copy_any(&src, &held.at().join("doc.bin"), &mut p).unwrap_err();
        assert_eq!(err.msg, "the destination folder moved during the copy");
        assert_eq!(test_take_spawns(), 0, "gio must not run after folder swap");
        assert!(
            fs::read_dir(&remote_dir).unwrap().next().is_none(),
            "replacement folder must stay untouched"
        );
        drop(held);

        // Swap during gio copy: check_parent must catch it before gio move publishes.
        let remote_mid = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/mid");
        fs::create_dir_all(&remote_mid).unwrap();
        let meta2 = fs::metadata(&remote_mid).unwrap();
        let held2 = DestDir::open(Selected::opened(
            &remote_mid.to_string_lossy(),
            (meta2.dev(), meta2.ino()),
        ))
        .unwrap();
        unsafe {
            env::set_var("REVIEW_GIO_MODE", "swap_parent");
            env::set_var("REVIEW_SWAP_DIR", &remote_mid);
        }
        let _ = test_take_spawns();
        let mut p2 = plain_progress(&cancel, &mut sink);
        let err2 = copy_any(&src, &held2.at().join("doc.bin"), &mut p2).unwrap_err();
        assert!(
            err2.msg.contains("the destination folder moved during the copy"),
            "{err2:?}"
        );
        assert!(
            err2.msg.contains(MTP_LEFTOVER) && err2.msg.contains(PREFIX),
            "moved parent must report leftover stage: {err2:?}"
        );
        assert!(p2.partial.is_none(), "must not point undo at replacement folder");
        assert_eq!(test_take_spawns(), 1, "must stop before gio move");
        assert!(!remote_mid.join("doc.bin").exists());
        let decoys: Vec<_> = fs::read_dir(&remote_mid)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(decoys.len(), 1, "decoy in replacement folder must survive: {decoys:?}");
        assert_eq!(fs::read(&decoys[0]).unwrap(), b"decoy-must-survive");
        let old_dir = remote_mid.with_file_name("mid_old");
        let moved_stages: Vec<_> = fs::read_dir(&old_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(PREFIX))
            .collect();
        assert_eq!(moved_stages.len(), 1, "original stage remains in mid_old");
    });
}

#[test]
fn b5_unremovable_stage_reports_leftover_and_partial_and_clean_enoent_stays_quiet() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!(
        "{module}::b5_unremovable_stage_reports_leftover_and_partial_and_clean_enoent_stays_quiet"
    );
    run_review_child(&full, "b5a", "fail_drop", "fail", |root| {
        test_set_min_bytes(Some(1));
        let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/drop");
        let local_dir = root.join("local");
        fs::create_dir_all(&remote_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let src = local_dir.join("big.bin");
        fs::write(&src, b"payload-for-drop-test").unwrap();
        let dst = remote_dir.join("big.bin");

        // 1. Dropped link: copy fails and remove fails -> names .flea-part- and sets p.partial.
        let cancel = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| {};
        let mut p = plain_progress(&cancel, &mut sink);
        let err = copy_any(&src, &dst, &mut p).unwrap_err();
        assert!(err.msg.contains("Connection reset by peer"), "{err:?}");
        assert!(err.msg.contains(MTP_LEFTOVER), "{err:?}");
        assert!(err.msg.contains(PREFIX), "must name leftover stage: {err:?}");
        let partial = p.partial.expect("unremovable stage must record p.partial");
        assert!(partial.file_name().unwrap().to_string_lossy().starts_with(PREFIX));

        // 2. Cancelled upload with timed-out remove -> stays cancelled + names leftover.
        test_set_remove_timeout(Some(Duration::from_millis(80)));
        unsafe {
            env::set_var("REVIEW_GIO_MODE", "cancel_drop");
            env::set_var("REVIEW_RM_MODE", "timeout");
        }
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel_flag);
        let ready = root.join("ready");
        let waiter = std::thread::spawn(move || {
            for _ in 0..200 {
                if ready.exists() {
                    flag.store(true, Ordering::Relaxed);
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let mut p2 = plain_progress(&cancel_flag, &mut sink);
        let err2 = copy_any(&src, &remote_dir.join("c.bin"), &mut p2).unwrap_err();
        waiter.join().unwrap();
        assert!(cancelled(&err2.msg), "must stay a cancel: {err2:?}");
        assert!(cancelled_without_failed_restore(&err2.msg), "{err2:?}");
        assert!(err2.msg.contains(MTP_LEFTOVER) && err2.msg.contains(PREFIX), "{err2:?}");
        assert!(p2.partial.is_none());

        // 3. Copy failed before creating stage: gio remove answers ENOENT -> no leftover warning.
        test_set_remove_timeout(None);
        unsafe {
            env::set_var("REVIEW_GIO_MODE", "fail_before_create");
            env::set_var("REVIEW_RM_MODE", "ok");
        }
        let mut p3 = plain_progress(&cancel, &mut sink);
        let err3 = copy_any(&src, &remote_dir.join("denied.bin"), &mut p3).unwrap_err();
        assert!(err3.msg.contains("Permission denied"), "{err3:?}");
        assert!(!err3.msg.contains(MTP_LEFTOVER), "ENOENT must not warn: {err3:?}");
        assert!(p3.partial.is_none());
    });
}

#[test]
fn b5_move_failed_or_cancelled_after_server_rename_recognizes_landed_file() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!(
        "{module}::b5_move_failed_or_cancelled_after_server_rename_recognizes_landed_file"
    );
    run_review_child(&full, "b5b", "move_renamed_then_fail", "fail", |root| {
        test_set_min_bytes(Some(1));
        let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/pub");
        let local_dir = root.join("local");
        fs::create_dir_all(&remote_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let src = local_dir.join("done.bin");
        let payload = b"already-renamed-on-server";
        fs::write(&src, payload).unwrap();

        // 1. Server completed rename before gio move errored -> recognized as landed Ok(()).
        let dst1 = remote_dir.join("done1.bin");
        let cancel = AtomicBool::new(false);
        let mut ticks = Vec::new();
        {
            let mut sink = |d: u64, t: u64| ticks.push((d, t));
            let mut p = plain_progress(&cancel, &mut sink);
            copy_any(&src, &dst1, &mut p).unwrap();
        }
        assert_eq!(fs::read(&dst1).unwrap(), payload);
        assert_eq!(ticks.last(), Some(&(payload.len() as u64, payload.len() as u64)));

        // 2. Server completed rename before gio move was cancelled -> recognized as landed Ok(()).
        unsafe { env::set_var("REVIEW_GIO_MODE", "move_renamed_then_cancel") };
        let dst2 = remote_dir.join("done2.bin");
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel_flag);
        let ready = root.join("ready");
        let waiter = std::thread::spawn(move || {
            for _ in 0..200 {
                if ready.exists() {
                    flag.store(true, Ordering::Relaxed);
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let mut ticks2 = Vec::new();
        {
            let mut sink = |d: u64, t: u64| ticks2.push((d, t));
            let mut p = plain_progress(&cancel_flag, &mut sink);
            copy_any(&src, &dst2, &mut p).unwrap();
        }
        waiter.join().unwrap();
        assert_eq!(fs::read(&dst2).unwrap(), payload);
        assert_eq!(ticks2.last(), Some(&(payload.len() as u64, payload.len() as u64)));

        // 3. gio move failed BEFORE rename and remove also failed -> names leftover + p.partial.
        unsafe { env::set_var("REVIEW_GIO_MODE", "move_fail_stuck") };
        let dst3 = remote_dir.join("done3.bin");
        let mut sink = |_: u64, _: u64| {};
        let mut p3 = plain_progress(&cancel, &mut sink);
        let err3 = copy_any(&src, &dst3, &mut p3).unwrap_err();
        assert!(!dst3.exists());
        assert!(err3.msg.contains(MTP_LEFTOVER) && err3.msg.contains(PREFIX), "{err3:?}");
        assert!(p3.partial.is_some());
    });
}

#[test]
fn b5_unmounted_folder_enoent_reports_leftover_and_partial() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!("{module}::b5_unmounted_folder_enoent_reports_leftover_and_partial");
    run_review_child(&full, "b5u", "fail_unmount", "ok", |root| {
        test_set_min_bytes(Some(1));
        let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/unmount");
        let local_dir = root.join("local");
        fs::create_dir_all(&remote_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let src = local_dir.join("big.bin");
        fs::write(&src, b"payload-for-unmount-test").unwrap();
        let dst = remote_dir.join("big.bin");

        let cancel = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| {};
        let mut p = plain_progress(&cancel, &mut sink);
        let err = copy_any(&src, &dst, &mut p).unwrap_err();
        assert!(err.msg.contains("Connection reset by peer"), "{err:?}");
        assert!(
            err.msg.contains(MTP_LEFTOVER) && err.msg.contains(PREFIX),
            "ENOENT after unmount must still report leftover: {err:?}"
        );
        let partial = p
            .partial
            .expect("non-cancel unmount ENOENT must record p.partial");
        assert!(partial.file_name().unwrap().to_string_lossy().starts_with(PREFIX));
    });
}

#[test]
fn b5_unremovable_and_timed_out_stages_narrow_mode_and_mark_error_partial() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!(
        "{module}::b5_unremovable_and_timed_out_stages_narrow_mode_and_mark_error_partial"
    );
    run_review_child(&full, "b5m", "fail_drop", "fail", |root| {
        test_set_min_bytes(Some(1));
        let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/priv");
        let local_dir = root.join("local");
        fs::create_dir_all(&remote_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let src = local_dir.join("secret.key");
        fs::write(&src, b"private-upload-key-material").unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o600)).unwrap();

        let stage_mode = |dir: &std::path::Path| -> u32 {
            let entry = fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().path())
                .find(|p| p.file_name().unwrap().to_string_lossy().starts_with(PREFIX))
                .expect("leftover stage file");
            entry.symlink_metadata().unwrap().permissions().mode() & 0o777
        };

        // 1. Failed removal narrows 0644 stage to 0600 and sets p.partial.
        let cancel = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| {};
        let mut p1 = plain_progress(&cancel, &mut sink);
        let err1 = copy_any(&src, &remote_dir.join("a.key"), &mut p1).unwrap_err();
        assert!(err1.msg.contains(MTP_LEFTOVER) && err1.msg.contains(PREFIX), "{err1:?}");
        assert!(p1.partial.is_some());
        assert_eq!(stage_mode(&remote_dir), 0o600, "failed remove must narrow stage mode");

        // 2. Timed-out removal on non-cancel error sets p.partial and skips extra share calls.
        let remote_dir2 = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/priv2");
        fs::create_dir_all(&remote_dir2).unwrap();
        test_set_remove_timeout(Some(Duration::from_millis(80)));
        unsafe { env::set_var("REVIEW_RM_MODE", "timeout") };
        let mut p2 = plain_progress(&cancel, &mut sink);
        let err2 = copy_any(&src, &remote_dir2.join("b.key"), &mut p2).unwrap_err();
        assert!(err2.msg.contains(MTP_LEFTOVER) && err2.msg.contains(PREFIX), "{err2:?}");
        assert!(p2.partial.is_some(), "non-cancel timeout must record p.partial");
        assert_eq!(stage_mode(&remote_dir2), 0o644, "timed-out remove must not touch share again");
    });
}

#[test]
fn download_rejects_same_size_named_source_replacement() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!("{module}::download_rejects_same_size_named_source_replacement");
    run_review_child(&full, "dlrep", "replace_src_same_size", "ok", |root| {
        test_set_min_bytes(Some(1));
        let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/src");
        let local_dir = root.join("local");
        fs::create_dir_all(&remote_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let src = remote_dir.join("report.bin");
        fs::write(&src, b"ORIGINAL-PAYLOAD-DATA").unwrap();
        let dst = local_dir.join("report.bin");

        let cancel = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| {};
        let mut p = plain_progress(&cancel, &mut sink);
        let err = copy_any(&src, &dst, &mut p).unwrap_err();
        assert_eq!(err.msg, "changed during the copy");
        assert!(!dst.exists(), "replaced source bytes must not be published");
        assert!(
            fs::read_dir(&local_dir).unwrap().next().is_none(),
            "local staging directory must be cleaned up"
        );
    });
}
