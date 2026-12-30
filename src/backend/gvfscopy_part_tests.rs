use super::*;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

fn preserved(mode: &str) {
    run_in_child(
        &format!("part_tests::a_gio_{mode}_does_not_own_part"),
        mode,
        |root| {
            test_set_min_bytes(Some(1));
            let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,user=gm/work");
            let local = root.join("local");
            fs::create_dir_all(&remote_dir).unwrap();
            fs::create_dir(&local).unwrap();
            let src = remote_dir.join("input");
            fs::write(&src, "source file").unwrap();
            let dst = local.join("result");
            let ready = root.join("ready");
            let cancel = AtomicBool::new(false);
            std::thread::scope(|scope| {
                if mode == "cancel_part" {
                    scope.spawn(|| {
                        for _ in 0..200 {
                            if ready.is_file() {
                                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(10));
                        }
                    });
                }
                let mut p = Progress {
                    cancel: &cancel, on_bytes: &mut |_, _| {}, partial: None, tree: None,
                    manifest: None, durability: None, for_move: false, copied_entries: 0,
                };
                assert!(copy_any(&src, &dst, &mut p).is_err());
                assert!(!dst.exists());
                let output = fs::read_to_string(&ready).unwrap();
                assert_eq!(fs::read_to_string(output).ok().as_deref(), Some("theirs"), "{mode}");
            });
        },
    );
}

#[test]
fn a_gio_occupied_part_does_not_own_part() {
    preserved("occupied_part");
}

#[test]
fn a_gio_error_part_does_not_own_part() {
    preserved("error_part");
}

#[test]
fn a_gio_cancel_part_does_not_own_part() {
    preserved("cancel_part");
}

fn completed_replacement(mode: &str) {
    run_in_child(&format!("part_tests::a_gio_{mode}_does_not_own_part"), mode, |root| {
        test_set_min_bytes(Some(1));
        let dir = root.join("gvfs/sftp:host=127.0.0.1,user=gm/work");
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("input");
        fs::write(&src, "source file").unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o644)).unwrap();
        let local = root.join("local");
        fs::create_dir(&local).unwrap();
        let dst = local.join("result");
        let cancel = AtomicBool::new(false);
        let mut sink = |_, _| {};
        let mut durability = crate::backend::durable::Durability::begin(&local);
        let mut p = Progress {
            cancel: &cancel, on_bytes: &mut sink, partial: None, tree: None,
            manifest: None, durability: Some(&mut durability), for_move: true, copied_entries: 0,
        };
        let result = std::thread::scope(|scope| {
            if mode == "swapped_cancel" {
                scope.spawn(|| {
                    for _ in 0..200 {
                        if root.join("ready").is_file() {
                            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                });
            }
            crate::backend::copyfile::move_cross_device(&src, &dst, &mut p)
        });
        let path = PathBuf::from(fs::read_to_string(root.join("ready")).unwrap());
        assert_eq!(fs::read_to_string(&src).ok().as_deref(), Some("source file"), "{result:?}");
        let expected = if mode == "swapped_equal" { "xxxxxxxxxxx" } else { "theirs" };
        assert_eq!(fs::read_to_string(&path).ok().as_deref(), Some(expected), "{result:?}");
        let meta = fs::metadata(&path).unwrap();
        assert_eq!(meta.mode() & 0o777, 0o600);
        assert_eq!(meta.mtime(), 946684800);
        assert!(result.is_err() && !dst.exists());
        assert_eq!(p.partial.as_deref(), path.parent());
        assert!(p.unverified_remnant());
        if mode == "swapped_cancel" {
            assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
        }
    });
}

#[test]
fn a_gio_swapped_short_does_not_own_part() {
    completed_replacement("swapped_short");
}

#[test]
fn a_gio_swapped_equal_does_not_own_part() {
    completed_replacement("swapped_equal");
}

#[test]
fn a_gio_swapped_cancel_does_not_own_part() {
    completed_replacement("swapped_cancel");
}

#[test]
fn a_gio_no_helper_streams_when_private_cleanup_is_unavailable() {
    run_in_child("part_tests::a_gio_no_helper_streams_when_private_cleanup_is_unavailable", "no_helper", |root| {
        test_set_min_bytes(Some(1));
        let dir = root.join("gvfs/sftp:host=127.0.0.1,user=gm/work");
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("input");
        fs::write(&src, "source file").unwrap();
        let local = root.join("local");
        fs::create_dir(&local).unwrap();
        fs::set_permissions(&local, fs::Permissions::from_mode(0o700)).unwrap();
        let dst = local.join("result");
        crate::backend::renamecompat::test_fail_renameat2(libc::EINVAL);
        let cancel = AtomicBool::new(false);
        let mut p = Progress {
            cancel: &cancel, on_bytes: &mut |_, _| {}, partial: None, tree: None,
            manifest: None, durability: None, for_move: false, copied_entries: 0,
        };
        copy_any(&src, &dst, &mut p).unwrap();
        assert_eq!(fs::read_to_string(&dst).unwrap(), "source file");
        assert_eq!(fs::read_dir(&local).unwrap().count(), 1);
        assert!(p.partial.is_none());
    });
}

#[test]
fn a_gio_cleanup_reports_the_private_directory_if_return_fails() {
    run_in_child("part_tests::a_gio_cleanup_reports_the_private_directory_if_return_fails", "error_with_sibling", |root| {
        test_set_min_bytes(Some(1));
        let dir = root.join("gvfs/sftp:host=127.0.0.1,user=gm/work");
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("input");
        fs::write(&src, "source file").unwrap();
        let local = root.join("local");
        fs::create_dir(&local).unwrap();
        let dst = local.join("result");
        crate::backend::undo::privatedir::faults::after_claim(|_| {
            crate::backend::undo::privatedir::faults::after_claim(|_| {
                crate::backend::renamecompat::test_fail_renameat2(libc::EIO);
            });
        });
        let cancel = AtomicBool::new(false);
        let mut p = Progress {
            cancel: &cancel, on_bytes: &mut |_, _| {}, partial: None, tree: None,
            manifest: None, durability: None, for_move: false, copied_entries: 0,
        };
        let error = copy_any(&src, &dst, &mut p).unwrap_err();
        let held = p.partial.unwrap();
        assert_eq!(fs::read_to_string(held.join("foreign")).unwrap(), "theirs", "{error:?}");
        assert!(held.parent().unwrap().file_name().unwrap().as_encoded_bytes().starts_with(b".flea-private-"));
        assert!(error.msg.contains(&*held.to_string_lossy()) && error.msg.contains("read or write"), "{error:?}");
    });
}
