use super::super::{test_set_min_bytes, test_take_spawns};
use crate::backend::copyfile::{copy_any, Progress, FIRST_CONFIRM_BYTES};
use crate::backend::copystage::PREFIX;
use crate::backend::durable::{self, Durability};
use crate::backend::fsinfo;
use crate::backend::testdir::TestDir;
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

#[path = "gvfscopy_up_tests.rs"]
mod up_tests;

#[path = "gvfscopy_cleanup_tests.rs"]
mod cleanup_tests;

const REVIEW_GIO: &str = r#"#!/usr/bin/env python3
import os, sys, time
from pathlib import Path

cmd = sys.argv[1]
args = sys.argv[sys.argv.index("--") + 1:]
mode = os.environ.get("REVIEW_GIO_MODE", "ok")

if cmd == "copy":
    src, dst = os.fsencode(args[0]), os.fsencode(args[1])
    if mode == "sftp_pull_0644":
        os.umask(0o022)
        data = open(src, "rb").read()
        with open(dst, "wb") as out:
            out.write(data)
        # Simulate gvfsd-sftp: G_FILE_CREATE_NONE creates 0644 and never narrows before close.
        parent = os.path.realpath(os.path.dirname(dst))
        pst = os.stat(parent)
        fst = os.stat(dst)
        Path(os.environ["REVIEW_PROBE"]).write_text(
            f"{os.fsdecode(parent)}\n{pst.st_mode & 0o777:o}\n{fst.st_mode & 0o777:o}\n"
        )
        sys.exit(0)
    if mode == "fail_drop":
        os.umask(0o022)
        with open(dst, "wb") as out:
            out.write(b"partial-upload-bytes")
        os.chmod(dst, 0o644)
        sys.stderr.write(f"gio: file://{args[1]}: Connection reset by peer\n")
        sys.exit(1)
    if mode == "fail_unmount":
        with open(dst, "wb") as out:
            out.write(b"partial-unmount-bytes")
        parent = Path(os.fsdecode(os.path.dirname(dst)))
        parent.rename(parent.with_name(parent.name + "_unmounted"))
        sys.stderr.write(f"gio: file://{args[1]}: Connection reset by peer\n")
        sys.exit(1)
    if mode == "fail_before_create":
        sys.stderr.write(f"gio: file://{args[1]}: Permission denied\n")
        sys.exit(1)
    if mode == "cancel_drop":
        os.umask(0o022)
        with open(dst, "wb") as out:
            out.write(b"partial-cancel-bytes")
        os.chmod(dst, 0o644)
        Path(os.environ["REVIEW_READY"]).write_bytes(b"1")
        time.sleep(30)
        sys.exit(0)
    if mode == "swap_parent":
        swap_dir = Path(os.environ["REVIEW_SWAP_DIR"])
        old_dir = swap_dir.with_name(swap_dir.name + "_old")
        with open(dst, "wb") as out:
            out.write(open(src, "rb").read())
        swap_dir.rename(old_dir)
        swap_dir.mkdir()
        # Plant a decoy with the exact same .flea-part-* leaf in the replacement folder.
        with open(dst, "wb") as decoy:
            decoy.write(b"decoy-must-survive")
        sys.exit(0)
    if mode == "replace_src_same_size":
        st = os.stat(src)
        orig = open(src, "rb").read()
        rep = bytes((b ^ 0xFF) for b in orig)
        tmp = os.path.join(os.path.dirname(src), b".swap-src")
        with open(tmp, "wb") as out:
            out.write(rep)
        os.utime(tmp, ns=(st.st_atime_ns, st.st_mtime_ns))
        os.replace(tmp, src)
        with open(dst, "wb") as out:
            out.write(open(src, "rb").read())
        sys.exit(0)
    data = open(src, "rb").read()
    half = len(data) // 2
    if "--progress" in sys.argv and half > 0:
        sys.stdout.write(f"\r\x1b[KTransferred {half}?bytes out of {len(data)}?bytes ({half}?bytes/s)")
        sys.stdout.flush()
    with open(dst, "wb") as out:
        out.write(data)
    if "--progress" in sys.argv:
        sys.stdout.write(f"\r\x1b[KTransferred {len(data)}?bytes out of {len(data)}?bytes ({len(data)}?bytes/s)\n")
        sys.stdout.flush()
elif cmd == "move":
    src, dst = os.fsencode(args[0]), os.fsencode(args[1])
    if mode == "move_renamed_then_fail":
        os.rename(src, dst)
        sys.stderr.write(f"gio: file://{args[1]}: Connection reset by peer\n")
        sys.exit(1)
    if mode == "move_renamed_then_cancel":
        os.rename(src, dst)
        Path(os.environ["REVIEW_READY"]).write_bytes(b"1")
        time.sleep(30)
        sys.exit(0)
    if mode == "move_fail_stuck":
        sys.stderr.write(f"gio: file://{args[1]}: Connection reset by peer\n")
        sys.exit(1)
    os.rename(src, dst)
elif cmd == "remove":
    p = os.fsencode(args[0])
    rm_mode = os.environ.get("REVIEW_RM_MODE", "ok")
    if rm_mode == "fail":
        sys.stderr.write(f"gio: file://{args[0]}: Host is down\n")
        sys.exit(1)
    if rm_mode == "timeout":
        time.sleep(30)
        sys.exit(1)
    if not os.path.lexists(p):
        sys.stderr.write(f"gio: file://{args[0]}: Error removing file: No such file or directory\n")
        sys.exit(1)
    os.unlink(p)
"#;

pub(super) fn run_review_child(
    full_test: &str,
    tag: &str,
    mode: &str,
    rm_mode: &str,
    body: impl FnOnce(&Path),
) {
    const CHILD: &str = "FLEA_GVFS_REVIEW_TEST_ROOT";
    if let Some(root) = env::var_os(CHILD) {
        let root = PathBuf::from(root);
        assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
        body(&root);
        return;
    }
    let sandbox = TestDir::new(&format!("gvfs-review-{tag}"));
    sandbox.script("gio", REVIEW_GIO);
    let path = env::var_os("PATH").unwrap_or_default();
    let path =
        env::join_paths(std::iter::once(sandbox.path().to_owned()).chain(env::split_paths(&path)))
            .unwrap();
    let output = Command::new(env::current_exe().unwrap())
        .arg("--exact")
        .arg(full_test)
        .current_dir(sandbox.path())
        .env(CHILD, sandbox.path())
        .env("XDG_RUNTIME_DIR", sandbox.path())
        .env("REVIEW_GIO_MODE", mode)
        .env("REVIEW_RM_MODE", rm_mode)
        .env("REVIEW_PROBE", sandbox.join("probe"))
        .env("REVIEW_READY", sandbox.join("ready"))
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(super) fn plain_progress<'a>(
    cancel: &'a AtomicBool,
    sink: &'a mut dyn FnMut(u64, u64),
) -> Progress<'a> {
    Progress {
        cancel,
        on_bytes: sink,
        tree: None,
        partial: None,
        manifest: None,
        durability: None,
        for_move: false,
        copied_entries: 0,
    }
}

#[test]
fn b1_download_hides_private_file_inside_0700_stage_dir_until_publish() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!("{module}::b1_download_hides_private_file_inside_0700_stage_dir_until_publish");
    run_review_child(&full, "b1", "sftp_pull_0644", "ok", |root| {
        test_set_min_bytes(Some(1));
        let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/priv");
        let local_dir = root.join("local");
        fs::create_dir_all(&remote_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        fs::set_permissions(&local_dir, fs::Permissions::from_mode(0o755)).unwrap();

        let src = remote_dir.join("secret.key");
        fs::write(&src, b"top-secret-key-material").unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o600)).unwrap();
        let dst = local_dir.join("secret.key");

        let cancel = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| {};
        let mut p = plain_progress(&cancel, &mut sink);
        copy_any(&src, &dst, &mut p).unwrap();

        let probe = fs::read_to_string(root.join("probe")).unwrap();
        let lines: Vec<&str> = probe.lines().collect();
        assert_eq!(lines.len(), 3, "probe output: {probe:?}");
        let stage_parent = Path::new(lines[0]);
        let parent_mode = u32::from_str_radix(lines[1], 8).unwrap();
        assert_ne!(
            stage_parent, local_dir,
            "gio must not write a 0644 stage file directly inside the destination folder"
        );
        assert_eq!(stage_parent.parent(), Some(local_dir.as_path()));
        assert!(stage_parent.file_name().unwrap().to_string_lossy().starts_with(PREFIX));
        assert_eq!(parent_mode, 0o700, "staging folder must be 0700 while gio writes");
        assert_eq!(dst.symlink_metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read(&dst).unwrap(), b"top-secret-key-material");
        assert!(!fs::read_dir(&local_dir).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(PREFIX)));
    });
}

#[test]
fn b2_upload_prechecks_free_space_before_spawning_gio() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!("{module}::b2_upload_prechecks_free_space_before_spawning_gio");
    run_review_child(&full, "b2", "ok", "ok", |root| {
        let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/work");
        let local_dir = root.join("local");
        fs::create_dir_all(&remote_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();

        let (info, _) = fsinfo::read_with_magic(&remote_dir);
        let info = info.expect("sandbox filesystem reports statfs");
        assert!(info.blocks > 0);
        let too_large = info.free.saturating_add(4 * 1024 * 1024);

        let huge = local_dir.join("huge.bin");
        fs::File::create(&huge).unwrap().set_len(too_large).unwrap();
        let dst = remote_dir.join("huge.bin");

        fsinfo::test_reset_statfs();
        let _ = test_take_spawns();
        let cancel = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| {};
        let mut p = plain_progress(&cancel, &mut sink);
        let err = copy_any(&huge, &dst, &mut p).unwrap_err();

        assert!(
            err.msg.contains("needs") && err.msg.contains("free."),
            "upload must refuse upfront with space error, got: {err:?}"
        );
        assert!(fsinfo::statfs_calls() >= 1, "upload must call statfs precheck");
        assert_eq!(test_take_spawns(), 0, "gio must not spawn when drive lacks room");
        assert!(!dst.exists() && fs::read_dir(&remote_dir).unwrap().next().is_none());
    });
}

#[test]
fn b3_large_download_to_batch_usb_stick_fsyncs_before_publish_and_reports_progress() {
    let (_, module) = module_path!().split_once("::").unwrap();
    let full = format!(
        "{module}::b3_large_download_to_batch_usb_stick_fsyncs_before_publish_and_reports_progress"
    );
    run_review_child(&full, "b3", "ok", "ok", |root| {
        let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/media");
        let local_dir = root.join("usb");
        fs::create_dir_all(&remote_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let len = FIRST_CONFIRM_BYTES + 4096;
        let src = remote_dir.join("movie.bin");
        fs::write(&src, vec![0x42u8; len as usize]).unwrap();

        let real = fs::canonicalize(&local_dir).unwrap();
        let mountinfo = format!("99 1 8:1 / {} rw,relatime - vfat /dev/sda1 rw\n", real.display());
        durable::test_reset();
        durable::test_mark_durable(&local_dir);
        durable::test_set_fake_mountinfo(Some(&mountinfo));
        let mut dur = Durability::begin(&local_dir);
        durable::test_set_fake_mountinfo(None);
        assert!(dur.durable && dur.batch_syncfs, "expected batch_syncfs USB target");

        let dst = local_dir.join("movie.bin");
        let cancel = AtomicBool::new(false);
        let mut ticks = Vec::new();
        {
            let mut sink = |done: u64, total: u64| ticks.push((done, total));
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
        }
        let (file_flushes, _) = durable::test_counts();
        assert_eq!(
            file_flushes, 1,
            "large download (>= 1 MiB) to batch_syncfs stick must fsync before publish"
        );
        assert!(
            ticks.iter().any(|&(d, t)| d > 0 && d < t),
            "durable download must emit progress while gio runs: {ticks:?}"
        );
        assert_eq!(ticks.last(), Some(&(len, len)));
        assert!(dur.flush_dirs().is_ok());

        // Prove fsync runs BEFORE publish and BEFORE 100% progress.
        durable::test_reset();
        durable::test_mark_durable(&local_dir);
        durable::test_set_fail_files(true);
        durable::test_set_fake_mountinfo(Some(&mountinfo));
        let mut dur2 = Durability::begin(&local_dir);
        durable::test_set_fake_mountinfo(None);
        let dst2 = local_dir.join("movie2.bin");
        let mut ticks2 = Vec::new();
        {
            let mut sink = |done: u64, total: u64| ticks2.push((done, total));
            let mut p = Progress {
                cancel: &cancel,
                on_bytes: &mut sink,
                tree: None,
                partial: None,
                manifest: None,
                durability: Some(&mut dur2),
                for_move: false,
                copied_entries: 0,
            };
            assert!(copy_any(&src, &dst2, &mut p).is_err());
        }
        assert!(!dst2.exists(), "failed fsync must not publish final name");
        assert!(
            !ticks2.iter().any(|&(d, _)| d >= len),
            "failed fsync must not report 100%: {ticks2:?}"
        );
    });
}
