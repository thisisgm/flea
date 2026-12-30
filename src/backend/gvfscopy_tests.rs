use super::super::gio::{clean_gio_error, parse_progress};
use super::{test_take_spawns, MIN_BYTES, SFTP_DOWNLOAD_MIN_BYTES};
use crate::backend::copyfile::{copy_any, Progress};
use crate::backend::copystage::PREFIX;
use crate::backend::testdir::TestDir;
use std::env;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, UNIX_EPOCH};

const FAKE_GIO: &str = r#"#!/usr/bin/env python3
import os, sys, time
from pathlib import Path

cmd = sys.argv[1]
args = sys.argv[sys.argv.index("--") + 1:]
log = Path(os.environ["FAKE_GIO_LOG"])
with log.open("ab") as f:
    f.write(cmd.encode() + b"\t" + os.fsencode(args[0]) + (b"\t" + os.fsencode(args[1]) if len(args) > 1 else b"") + b"\n")

mode = os.environ.get("FAKE_GIO_MODE", "ok")
if cmd == "copy":
    src, dst = os.fsencode(args[0]), os.fsencode(args[1])
    if mode in ("occupied_part", "error_part", "cancel_part"):
        with open(dst, "wb") as out:
            out.write(b"theirs")
        Path(os.environ["FAKE_GIO_READY"]).write_bytes(dst)
        if mode == "occupied_part":
            print("overwrite?")
            sys.exit(0)
        elif mode == "error_part":
            sys.stderr.write(f"gio: file://{args[1]}: Connection reset by peer\n")
        else:
            time.sleep(30)
        sys.exit(1)
    if mode == "fail_enospc":
        with open(dst, "wb") as out:
            out.write(b"partial")
        sys.stderr.write(f"gio: file://{args[0]}: Error writing to file: No space left on device\n")
        sys.exit(1)
    if mode == "short":
        with open(dst, "wb") as out:
            out.write(b"tiny")
        sys.exit(0)
    if mode == "cancel":
        with open(dst, "wb") as out:
            out.write(b"half")
        Path(os.environ["FAKE_GIO_READY"]).write_bytes(b"1")
        time.sleep(30)
        sys.exit(0)
    if mode == "appear":
        appear = os.fsencode(os.environ["FAKE_GIO_APPEAR"])
        with open(appear, "wb") as out:
            out.write(b"existing-winner")
    if mode == "mutate_src":
        m = os.fsencode(os.environ["FAKE_GIO_MUTATE"])
        with open(m, "wb") as out:
            out.write(b"mutated-during-read" * 10)
    data = open(src, "rb").read()
    if "-p" in sys.argv or "--progress" in sys.argv:
        half = len(data) // 2
        sys.stdout.write(f"\r\x1b[KTransferred {half}?bytes out of {len(data)}?bytes ({half}?bytes/s)")
        sys.stdout.flush()
    if os.path.lexists(dst) and ("-i" in sys.argv or "--interactive" in sys.argv):
        sys.stdout.write(f"copy: overwrite {args[1]}? ")
        sys.stdout.flush()
        sys.exit(0)
    with open(dst, "wb") as out:
        out.write(data)
    st = os.stat(src)
    os.chmod(dst, st.st_mode & 0o777)
    os.utime(dst, (st.st_atime, st.st_mtime))
    if "-p" in sys.argv or "--progress" in sys.argv:
        sys.stdout.write(f"\r\x1b[KTransferred {len(data)}?bytes out of {len(data)}?bytes ({len(data)}?bytes/s)\n")
        sys.stdout.flush()
elif cmd == "move":
    src, dst = os.fsencode(args[0]), os.fsencode(args[1])
    if os.path.lexists(dst):
        sys.stdout.write(f"move: overwrite {args[1]}? ")
        sys.stdout.flush()
        sys.exit(0)
    os.rename(src, dst)
elif cmd == "remove":
    p = os.fsencode(args[0])
    if os.path.lexists(p):
        os.unlink(p)
"#;

pub(super) fn run_in_child(test_name: &str, mode: &str, body: impl FnOnce(&Path)) {
    const CHILD: &str = "FLEA_GVFS_COPY_TEST_ROOT";
    if let Some(root) = env::var_os(CHILD) {
        let root = PathBuf::from(root);
        assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
        body(&root);
        return;
    }
    let leaf = test_name.rsplit("::").next().unwrap_or(test_name);
    let sandbox = TestDir::new(&format!("gvfs-copy-{leaf}"));
    sandbox.script("gio", FAKE_GIO);
    let path = env::var_os("PATH").unwrap_or_default();
    let path =
        env::join_paths(std::iter::once(sandbox.path().to_owned()).chain(env::split_paths(&path)))
            .unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    // Both places a test can stand in; a name that matches nothing would pass without running.
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", &format!("{module}::{test_name}")])
        .arg(format!("{module}::edge::{test_name}"))
        .current_dir(sandbox.path())
        .env(CHILD, sandbox.path())
        .env("XDG_RUNTIME_DIR", sandbox.path())
        .env("FAKE_GIO_LOG", sandbox.join("gio.log"))
        .env("FAKE_GIO_MODE", mode)
        .env("FAKE_GIO_READY", sandbox.join("ready"))
        .env("FAKE_GIO_APPEAR", sandbox.join("appear"))
        .env("FAKE_GIO_MUTATE", sandbox.join("mutate"))
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains(" 1 passed"),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn parses_gio_progress_and_cleans_error_prefix() {
    assert_eq!(
        parse_progress("Transferred 32.8?kB out of 5.2?MB (32.8?kB/s)"),
        Some(32_800)
    );
    assert_eq!(
        parse_progress("Transferred 5.2\u{00a0}MB out of 5.2\u{00a0}MB (5.2\u{00a0}MB/s)"),
        Some(5_200_000)
    );
    assert_eq!(
        parse_progress("Transferred 512 bytes out of 1024 bytes (512 bytes/s)"),
        Some(512)
    );
    assert_eq!(
        parse_progress("Transferred 1.5 GiB out of 2.0 GiB (10 MiB/s)"),
        Some(1_610_612_736)
    );
    assert_eq!(parse_progress("copy: overwrite /x?"), None);
    assert_eq!(
        clean_gio_error(
            "gio: file:///proc/42/fd/7: Error writing to file: No space left on device\n"
        ),
        "Error writing to file: No space left on device"
    );
}

#[test]
fn routes_sftp_and_smb_both_ways_and_keeps_dav_gvfs_and_archive_on_fuse() {
    use super::super::mtp::{gvfs_route, GvfsRoute};
    let uid = crate::backend::manifestdir::current_uid();
    let root = PathBuf::from(format!("/run/user/{uid}/gvfs"));
    let local = Path::new("/tmp/local.bin");
    for share in [
        "sftp:host=127.0.0.1,port=22222,user=gm/dir/a.bin",
        "smb-share:port=2445,server=127.0.0.1,share=lab/dir/a.bin",
    ] {
        let remote = root.join(share);
        assert_eq!(
            gvfs_route(local, &remote),
            Some(GvfsRoute::Upload),
            "{share}"
        );
        assert_eq!(
            gvfs_route(&remote, local),
            Some(GvfsRoute::Download),
            "{share}"
        );
    }
    let sftp = root.join("sftp:host=a/file");
    let smb = root.join("smb-share:server=b,share=s/file");
    assert_eq!(
        gvfs_route(&sftp, &smb),
        None,
        "gvfs-to-gvfs keeps FUSE path"
    );
    assert_eq!(gvfs_route(&sftp, &sftp), None, "same-share keeps FUSE path");
    for excluded in [
        "dav:host=127.0.0.1,port=28080,ssl=false/dir/a.bin",
        "davs:host=example.com/dir/a.bin",
        "archive:host=file%3A%2F%2F%2Fa.zip/f.bin",
        "mtp:host=Phone/Storage/f.bin",
        "gphoto2:host=Cam/DCIM/f.jpg",
        "afc:host=Phone/DCIM/f.jpg",
    ] {
        let p = root.join(excluded);
        assert_eq!(
            gvfs_route(local, &p),
            None,
            "write to {excluded} stays on FUSE"
        );
        assert_eq!(
            gvfs_route(&p, local),
            None,
            "read from {excluded} stays on FUSE"
        );
        assert_eq!(
            gvfs_route(&p, &sftp),
            None,
            "{excluded} to sftp stays on FUSE"
        );
    }
    assert_eq!(
        gvfs_route(local, &root.join("sftp:host=a")),
        None,
        "mount root is not a file"
    );
    assert_eq!(
        gvfs_route(local, &root.join("sftp:host=a/../b/c")),
        None,
        "dot-dot escape refused"
    );
}

#[test]
fn sftp_downloads_use_a_higher_gio_threshold() {
    use super::super::mtp::GvfsRoute::{Download, Upload};
    use super::route_for;

    let uid = crate::backend::manifestdir::current_uid();
    let root = PathBuf::from(format!("/run/user/{uid}/gvfs"));
    let local = Path::new("/tmp/local.bin");
    let sftp = root.join("sftp:host=server/file");
    let smb = root.join("smb-share:server=server,share=docs/file");

    assert_eq!(route_for(&sftp, local, 512 * 1024 - 1), None);
    assert_eq!(route_for(&sftp, local, 768 * 1024 - 1), None);
    assert_eq!(route_for(&sftp, local, 768 * 1024), Some(Download));
    assert_eq!(route_for(local, &sftp, MIN_BYTES), Some(Upload));
    assert_eq!(route_for(&smb, local, MIN_BYTES), Some(Download));
    assert_eq!(route_for(local, &smb, MIN_BYTES), Some(Upload));
}

#[test]
fn a_streamed_download_sets_its_mode_only_where_gio_would_write() {
    use super::streams_with_mode;
    use crate::backend::copyread::FUSE_MAGIC;

    const EXT4: Option<i64> = Some(0xEF53);
    let uid = crate::backend::manifestdir::current_uid();
    let source = PathBuf::from(format!("/run/user/{uid}/gvfs/sftp:host=server/file"));
    let local = Path::new("/tmp/local.bin");
    assert!(streams_with_mode(&source, local, MIN_BYTES, EXT4));
    assert!(!streams_with_mode(&source, local, MIN_BYTES - 1, EXT4));
    // mergerfs and sshfs keep the mode that the folder's list or the server's umask gave.
    assert!(!streams_with_mode(&source, local, MIN_BYTES, Some(FUSE_MAGIC)));
    assert!(!streams_with_mode(&source, local, MIN_BYTES, None));
}

#[test]
fn small_files_stay_on_fuse_and_large_files_use_staged_gio_both_ways() {
    run_in_child(
        "small_files_stay_on_fuse_and_large_files_use_staged_gio_both_ways",
        "ok",
        |root| {
            let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,port=22222,user=gm/work");
            let local_dir = root.join("local");
            fs::create_dir_all(&remote_dir).unwrap();
            fs::create_dir_all(&local_dir).unwrap();

            // Below threshold (0 B and 1 KiB): 0 gio spawns both ways.
            let tiny_src = local_dir.join("tiny.bin");
            fs::write(&tiny_src, vec![b't'; 1024]).unwrap();
            let empty_src = local_dir.join("empty.bin");
            fs::write(&empty_src, b"").unwrap();
            let cancel = AtomicBool::new(false);
            let mut sink = |_: u64, _: u64| {};
            for src in [&tiny_src, &empty_src] {
                let dst = remote_dir.join(src.file_name().unwrap());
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
                copy_any(src, &dst, &mut p).unwrap();
            }
            assert_eq!(
                test_take_spawns(),
                0,
                "files below 64 KiB must not spawn gio"
            );

            // A file at the SFTP download threshold uses GIO in both directions.
            let big_src = local_dir.join("big.bin");
            let payload = vec![0x5Au8; SFTP_DOWNLOAD_MIN_BYTES as usize];
            fs::write(&big_src, &payload).unwrap();
            fs::set_permissions(&big_src, fs::Permissions::from_mode(0o751)).unwrap();
            let mtime = UNIX_EPOCH + Duration::from_secs(1_700_000_123);
            fs::File::options()
                .write(true)
                .open(&big_src)
                .unwrap()
                .set_modified(mtime)
                .unwrap();

            let remote_dst = remote_dir.join("big.bin");
            let mut up_ticks = Vec::new();
            {
                let mut on_bytes = |done: u64, total: u64| up_ticks.push((done, total));
                let mut p = Progress {
                    cancel: &cancel,
                    on_bytes: &mut on_bytes,
                    tree: None,
                    partial: None,
                    manifest: None,
                    durability: None,
                    for_move: false,
                    copied_entries: 0,
                };
                copy_any(&big_src, &remote_dst, &mut p).unwrap();
            }
            assert_eq!(
                test_take_spawns(),
                2,
                "upload spawns gio copy then gio move"
            );
            assert_eq!(fs::read(&remote_dst).unwrap(), payload);
            assert!(
                up_ticks.iter().any(|&(d, t)| d > 0 && d < t),
                "upload progress moved: {up_ticks:?}"
            );

            let dl_dst = local_dir.join("dl.bin");
            let mut dl_ticks = Vec::new();
            {
                let mut on_bytes = |done: u64, total: u64| dl_ticks.push((done, total));
                let mut p = Progress {
                    cancel: &cancel,
                    on_bytes: &mut on_bytes,
                    tree: None,
                    partial: None,
                    manifest: None,
                    durability: None,
                    for_move: false,
                    copied_entries: 0,
                };
                copy_any(&remote_dst, &dl_dst, &mut p).unwrap();
            }
            assert_eq!(
                test_take_spawns(),
                1,
                "download spawns gio copy only, publishes via local rename"
            );
            assert_eq!(fs::read(&dl_dst).unwrap(), payload);
            assert!(
                dl_ticks.iter().any(|&(d, t)| d > 0 && d < t),
                "download progress moved: {dl_ticks:?}"
            );
            let dl_meta = dl_dst.symlink_metadata().unwrap();
            assert_eq!(dl_meta.mtime(), 1_700_000_123);
            assert_eq!(
                dl_meta.permissions().mode() & 0o777,
                crate::backend::copyfile::keep_mode(0o751)
            );

            let log = fs::read_to_string(root.join("gio.log")).unwrap();
            let lines: Vec<&str> = log.lines().collect();
            assert_eq!(lines.len(), 3, "exact gio log: {log}");
            assert!(
                lines[0].starts_with("copy\t") && lines[0].contains(PREFIX),
                "upload staged under temp name: {}",
                lines[0]
            );
            assert!(
                lines[1].starts_with("move\t") && lines[1].contains(PREFIX),
                "upload published temp name: {}",
                lines[1]
            );
            assert!(
                lines[2].starts_with("copy\t") && lines[2].contains(PREFIX),
                "download staged under temp name: {}",
                lines[2]
            );
        },
    );
}

#[path = "gvfscopy_edge_tests.rs"]
mod edge;

#[path = "gvfscopy_review_tests.rs"]
mod review;
