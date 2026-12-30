use super::super::{test_set_min_bytes, test_take_spawns, MIN_BYTES, SFTP_DOWNLOAD_MIN_BYTES};
use super::run_in_child;
use crate::backend::copyfile::{copy_any, Progress};
use crate::backend::copystage::PREFIX;
use crate::backend::durable::{self, Durability};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[test]
fn download_flushes_durable_dest_and_handles_special_names() {
    run_in_child(
        "download_flushes_durable_dest_and_handles_special_names",
        "ok",
        |root| {
            test_set_min_bytes(Some(1));
            let remote_dir =
                root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/dir space%20#q?");
            let local_dir = root.join("local");
            fs::create_dir_all(&remote_dir).unwrap();
            fs::create_dir_all(&local_dir).unwrap();

            durable::test_reset();
            durable::test_mark_durable(&local_dir);
            let weird = OsStr::from_bytes(b"a b%25#?\n-bad\xff.bin");
            let src = remote_dir.join(weird);
            let dst = local_dir.join(weird);
            fs::write(&src, b"special-payload").unwrap();

            let mut dur = Durability::begin(&local_dir);
            assert!(dur.durable);
            let cancel = AtomicBool::new(false);
            let mut sink = |_: u64, _: u64| {};
            let mut p = Progress {
                cancel: &cancel,
                on_bytes: &mut sink,
                tree: None,
                partial: None,
                manifest: None,
                durability: Some(&mut dur),
                for_move: false,
                copied_entries: 0,
            };
            copy_any(&src, &dst, &mut p).unwrap();
            assert_eq!(fs::read(&dst).unwrap(), b"special-payload");
            let (file_flushes, _) = durable::test_counts();
            assert_eq!(
                file_flushes, 1,
                "durable download must fsync the file before publish"
            );
            assert!(
                durable::test_touch_calls() >= 1,
                "durable download must touch destination dir"
            );
        },
    );
}

#[test]
fn concurrent_destination_is_never_overwritten_and_temp_is_removed() {
    run_in_child(
        "concurrent_destination_is_never_overwritten_and_temp_is_removed",
        "appear",
        |root| {
            test_set_min_bytes(Some(1));
            let remote_dir = root.join("gvfs/smb-share:port=2445,server=127.0.0.1,share=lab/work");
            let local_dir = root.join("local");
            fs::create_dir_all(&remote_dir).unwrap();
            fs::create_dir_all(&local_dir).unwrap();

            // Upload race: destination appears while gio copy runs.
            let src = local_dir.join("a.bin");
            fs::write(&src, b"incoming-upload").unwrap();
            let dst = remote_dir.join("a.bin");
            unsafe { env::set_var("FAKE_GIO_APPEAR", &dst) };
            let cancel = AtomicBool::new(false);
            let mut sink = |_: u64, _: u64| {};
            let mut p = Progress {
                cancel: &cancel,
                on_bytes: &mut sink,
                tree: None,
                partial: None,
                manifest: None,
                durability: None,
                for_move: false,
                copied_entries: 0,
            };
            let err = copy_any(&src, &dst, &mut p).unwrap_err();
            assert_eq!(err.msg, "already exists");
            assert_eq!(fs::read(&dst).unwrap(), b"existing-winner");
            assert!(!fs::read_dir(&remote_dir).unwrap().any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(PREFIX)));

            // Download race: local destination appears while gio copy runs.
            let dl = local_dir.join("dl.bin");
            unsafe { env::set_var("FAKE_GIO_APPEAR", &dl) };
            let mut p = Progress {
                cancel: &cancel,
                on_bytes: &mut sink,
                tree: None,
                partial: None,
                manifest: None,
                durability: None,
                for_move: false,
                copied_entries: 0,
            };
            let err = copy_any(&dst, &dl, &mut p).unwrap_err();
            assert_eq!(err.msg, "already exists");
            assert_eq!(fs::read(&dl).unwrap(), b"existing-winner");
            assert!(!fs::read_dir(&local_dir).unwrap().any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(PREFIX)));
        },
    );
}

#[test]
fn failure_short_file_and_mutated_source_leave_nothing_at_destination() {
    run_in_child(
        "failure_short_file_and_mutated_source_leave_nothing_at_destination",
        "fail_enospc",
        |root| {
            test_set_min_bytes(Some(1));
            let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/work");
            let local_dir = root.join("local");
            fs::create_dir_all(&remote_dir).unwrap();
            fs::create_dir_all(&local_dir).unwrap();
            let src = remote_dir.join("big.bin");
            fs::write(&src, b"0123456789abcdef").unwrap();
            let dst = local_dir.join("big.bin");
            let cancel = AtomicBool::new(false);
            let mut sink = |_: u64, _: u64| {};
            let mut p = Progress {
                cancel: &cancel,
                on_bytes: &mut sink,
                tree: None,
                partial: None,
                manifest: None,
                durability: None,
                for_move: false,
                copied_entries: 0,
            };
            let err = copy_any(&src, &dst, &mut p).unwrap_err();
            assert!(
                err.path.ends_with("big.bin") && err.msg.contains("No space left on device"),
                "{err:?}"
            );
            assert!(!dst.exists());
            let left = p.partial.take().expect("GIO could not prove whose file was there");
            assert_eq!(fs::read(left.join("part")).unwrap(), b"partial");
            fs::remove_file(left.join("part")).unwrap();
            fs::remove_dir(left).unwrap();

            unsafe { env::set_var("FAKE_GIO_MODE", "short") };
            let mut p = Progress {
                cancel: &cancel,
                on_bytes: &mut sink,
                tree: None,
                partial: None,
                manifest: None,
                durability: None,
                for_move: false,
                copied_entries: 0,
            };
            let err = copy_any(&src, &dst, &mut p).unwrap_err();
            assert!(err.path.ends_with("big.bin"), "{err:?}");
            assert!(!dst.exists() && fs::read_dir(&local_dir).unwrap().next().is_none());

            unsafe {
                env::set_var("FAKE_GIO_MODE", "mutate_src");
                env::set_var("FAKE_GIO_MUTATE", &src);
            }
            let mut p = Progress {
                cancel: &cancel,
                on_bytes: &mut sink,
                tree: None,
                partial: None,
                manifest: None,
                durability: None,
                for_move: false,
                copied_entries: 0,
            };
            let err = copy_any(&src, &dst, &mut p).unwrap_err();
            assert_eq!(err.msg, "changed during the copy");
            assert!(!dst.exists() && fs::read_dir(&local_dir).unwrap().next().is_none());
        },
    );
}

#[test]
fn cancel_mid_copy_kills_gio_and_leaves_no_temp_file() {
    run_in_child(
        "cancel_mid_copy_kills_gio_and_leaves_no_temp_file",
        "cancel",
        |root| {
            test_set_min_bytes(Some(1));
            let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/work");
            let local_dir = root.join("local");
            fs::create_dir_all(&remote_dir).unwrap();
            fs::create_dir_all(&local_dir).unwrap();
            let src = local_dir.join("c.bin");
            fs::write(&src, b"cancel-me").unwrap();
            let dst = remote_dir.join("c.bin");
            let cancel = std::sync::Arc::new(AtomicBool::new(false));
            let flag = std::sync::Arc::clone(&cancel);
            let ready = root.join("ready");
            let waiter = std::thread::spawn(move || {
                for _ in 0..200 {
                    if ready.exists() {
                        flag.store(true, std::sync::atomic::Ordering::Relaxed);
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            });
            let mut sink = |_: u64, _: u64| {};
            let mut p = Progress {
                cancel: &cancel,
                on_bytes: &mut sink,
                tree: None,
                partial: None,
                manifest: None,
                durability: None,
                for_move: false,
                copied_entries: 0,
            };
            let err = copy_any(&src, &dst, &mut p).unwrap_err();
            waiter.join().unwrap();
            assert_eq!(err.msg, "cancelled");
            assert!(
                fs::read_dir(&remote_dir).unwrap().next().is_none(),
                "cancel must leave nothing behind"
            );
        },
    );
}

#[test]
fn tree_copy_and_post_list_change_through_mount_work_both_ways() {
    run_in_child(
        "tree_copy_and_post_list_change_through_mount_work_both_ways",
        "ok",
        |root| {
            let remote_root = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/work");
            let local_root = root.join("local");
            let src_tree = local_root.join("tree");
            fs::create_dir_all(&remote_root).unwrap();
            fs::create_dir_all(&src_tree).unwrap();
            let big = vec![0xABu8; MIN_BYTES as usize];
            fs::write(src_tree.join("big.bin"), &big).unwrap();
            fs::write(src_tree.join("small.txt"), b"tiny").unwrap();
            fs::write(src_tree.join("empty"), b"").unwrap();
            std::os::unix::fs::symlink("/target/kept", src_tree.join("link")).unwrap();

            let remote_tree = remote_root.join("tree");
            let cancel = AtomicBool::new(false);
            let mut sink = |_: u64, _: u64| {};
            let mut p = Progress {
                cancel: &cancel,
                on_bytes: &mut sink,
                tree: None,
                partial: None,
                manifest: None,
                durability: None,
                for_move: false,
                copied_entries: 0,
            };
            copy_any(&src_tree, &remote_tree, &mut p).unwrap();
            assert_eq!(
                test_take_spawns(),
                2,
                "only the >= 64 KiB file uses gio in a tree upload"
            );
            assert_eq!(fs::read(remote_tree.join("big.bin")).unwrap(), big);
            assert_eq!(
                fs::read_link(remote_tree.join("link")).unwrap(),
                Path::new("/target/kept")
            );

            // Edit big.bin through the mounted path after listing/uploading, then download whole tree.
            let updated = vec![0xCDu8; (SFTP_DOWNLOAD_MIN_BYTES as usize) + 123];
            fs::write(remote_tree.join("big.bin"), &updated).unwrap();
            let dl_tree = local_root.join("dl_tree");
            let mut p = Progress {
                cancel: &cancel,
                on_bytes: &mut sink,
                tree: None,
                partial: None,
                manifest: None,
                durability: None,
                for_move: false,
                copied_entries: 0,
            };
            copy_any(&remote_tree, &dl_tree, &mut p).unwrap();
            assert_eq!(
                test_take_spawns(),
                1,
                "only the file above the SFTP download threshold uses gio"
            );
            assert_eq!(fs::read(dl_tree.join("big.bin")).unwrap(), updated);
            assert_eq!(fs::read(dl_tree.join("small.txt")).unwrap(), b"tiny");
            assert_eq!(fs::read(dl_tree.join("empty")).unwrap(), b"");
            assert_eq!(
                fs::read_link(dl_tree.join("link")).unwrap(),
                Path::new("/target/kept")
            );
        },
    );
}

// A default ACL that withholds everything from others narrows a new file; the copy sets the source's mode after that, streamed or not.
#[test]
fn downloads_of_every_size_keep_their_mode_in_a_folder_with_a_default_acl() {
    run_in_child(
        "downloads_of_every_size_keep_their_mode_in_a_folder_with_a_default_acl",
        "ok",
        |root| {
            let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/work");
            let local_dir = root.join("local");
            fs::create_dir_all(&remote_dir).unwrap();
            fs::create_dir_all(&local_dir).unwrap();
            // Version 2, then user rwx, group and others nothing.
            let mut list = 2u32.to_le_bytes().to_vec();
            for (tag, perm) in [(1u16, 7u16), (4, 0), (0x20, 0)] {
                list.extend(tag.to_le_bytes());
                list.extend(perm.to_le_bytes());
                list.extend(u32::MAX.to_le_bytes());
            }
            let folder = fs::File::open(&local_dir).unwrap();
            rustix::fs::fsetxattr(&folder, "system.posix_acl_default", &list, rustix::fs::XattrFlags::empty()).unwrap();
            fs::write(local_dir.join("probe"), b"").unwrap();
            let probe = fs::metadata(local_dir.join("probe")).unwrap();
            assert_eq!(probe.permissions().mode() & 0o777, 0o600, "the list applies");
            for (len, spawns) in [
                (MIN_BYTES, 0),
                (SFTP_DOWNLOAD_MIN_BYTES - 1, 0),
                (SFTP_DOWNLOAD_MIN_BYTES, 1),
            ] {
                let (src, dst) = (remote_dir.join("run"), local_dir.join(len.to_string()));
                fs::write(&src, vec![7u8; len as usize]).unwrap();
                fs::set_permissions(&src, fs::Permissions::from_mode(0o751)).unwrap();
                let cancel = AtomicBool::new(false);
                let mut sink = |_: u64, _: u64| {};
                let mut p = Progress {
                    cancel: &cancel,
                    on_bytes: &mut sink,
                    tree: None,
                    partial: None,
                    manifest: None,
                    durability: None,
                    for_move: false,
                    copied_entries: 0,
                };
                copy_any(&src, &dst, &mut p).unwrap();
                assert_eq!(test_take_spawns(), spawns, "{len}");
                let mode = fs::metadata(&dst).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, crate::backend::copyfile::keep_mode(0o751), "{len}");
            }
        },
    );
}

#[path = "gvfscopy_part_tests.rs"]
mod part_tests;
