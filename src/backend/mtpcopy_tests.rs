use super::{cancel_err, check_parent, parent_error, with_leftover};
use crate::backend::collide::{cancelled, cancelled_without_failed_restore, STILL_IN_TRASH};
use crate::backend::copyfile::{copy_any, Progress};
use crate::backend::testdir::TestDir;
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[test]
fn mtp_leftover_preserves_cancel_and_restore_outcomes() {
    let path = Path::new("/Storage/file; the item it replaced is still in the Trash");
    let cancel = AtomicBool::new(false);
    let mut sink = |_, _| {};
    let mut durability = crate::backend::durable::Durability::begin(path);
    let mut progress = crate::backend::copystage_tests::quiet(&cancel, &mut sink);
    progress.durability = Some(&mut durability);
    let error = with_leftover(&mut progress, cancel_err(path));
    assert!(progress.unverified_remnant());
    assert!(progress.partial.is_none());
    assert!(cancelled(&error.msg));
    assert!(cancelled_without_failed_restore(&error.msg));
    let restore_failed = format!("{}{STILL_IN_TRASH} (permission denied)", error.msg);
    assert!(cancelled(&restore_failed));
    assert!(!cancelled_without_failed_restore(&restore_failed));
}

#[test]
fn distinguishes_parent_stat_errors_from_replaced_folders() {
    let sandbox = TestDir::new("mtp-parent");
    let original = sandbox.dir("original");
    let named = original.join("leaf");
    let held = fs::metadata(&original).unwrap();
    let injected = io::Error::from_raw_os_error(libc::EIO);
    let expected = format!("could not check the destination folder: {injected}");
    assert_eq!(parent_error(&named, &injected).msg, expected);
    assert_eq!(
        check_parent(&named, &held, Err(injected)).unwrap_err().msg,
        expected
    );
    let replacement = sandbox.dir("replacement");
    assert_eq!(
        check_parent(&named, &held, fs::metadata(replacement))
            .unwrap_err()
            .msg,
        "the destination folder moved during the copy"
    );
}

const GIO: &str = r#"#!/usr/bin/env python3
import os
from pathlib import Path
import socket
import sys

target = Path('gvfs/mtp:host=Phone') / sys.argv[-1].removeprefix('mtp://Phone/')
with open('calls', 'a') as log:
    print(target.name, file=log)
with target.open('xb') as out:
    out.write(Path(sys.argv[-2]).read_bytes())

if not Path('swap').exists():
    with socket.socket(socket.AF_UNIX) as listener:
        listener.bind('swap')
        listener.listen()
        listener.settimeout(5)
        if os.fork() == 0:
            os.closerange(0, 3)
            conn, _ = listener.accept()
            with conn:
                conn.settimeout(5)
                assert conn.recv(1) == b'S'
                target.parent.rename(target.parent.with_name('held'))
                target.parent.mkdir()
                conn.sendall(b'Y')
            os._exit(0)
"#;

#[test]
fn pre_gio_guard_rejects_replaced_tree_parent() {
    const CHILD: &str = "FLEA_MTP_PARENT_TEST_ROOT";
    if let Some(root) = env::var_os(CHILD) {
        let root = PathBuf::from(root);
        assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
        copy_with_parent_swap(&root);
        return;
    }

    let sandbox = TestDir::new("mtp-parent-swap");
    sandbox.script("gio", GIO);
    let path = env::var_os("PATH").unwrap_or_default();
    let path =
        env::join_paths(std::iter::once(sandbox.path().to_owned()).chain(env::split_paths(&path)))
            .unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    let output = Command::new(env::current_exe().unwrap())
        .arg("--exact")
        .arg(format!(
            "{module}::pre_gio_guard_rejects_replaced_tree_parent"
        ))
        .current_dir(sandbox.path())
        .env(CHILD, sandbox.path())
        .env("XDG_RUNTIME_DIR", sandbox.path())
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(
        output.status.success() && sandbox.join("calls").is_file(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn copy_with_parent_swap(root: &Path) {
    let source = root.join("source");
    let storage = root.join("gvfs/mtp:host=Phone/Storage");
    let target = storage.join("tree");
    fs::create_dir_all(&storage).unwrap();
    fs::create_dir(&source).unwrap();
    fs::write(source.join("a"), b"one").unwrap();
    fs::write(source.join("b"), b"two").unwrap();

    let mut progress = Progress {
        cancel: &AtomicBool::new(false),
        on_bytes: &mut |done, total| {
            assert_eq!((done, total), (3, 0));
            // The first leaf has passed its post-GIO checks before releasing the fake's swap.
            let mut swap = UnixStream::connect("swap").unwrap();
            swap.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            swap.write_all(b"S").unwrap();
            let mut ack = [0];
            swap.read_exact(&mut ack).unwrap();
            assert_eq!(&ack, b"Y");
        },
        tree: None,
        partial: None,
        manifest: None,
        durability: None,
        for_move: false,
        copied_entries: 0,
    };
    let error = copy_any(&source, &target, &mut progress).unwrap_err();
    let calls = fs::read_to_string(root.join("calls")).unwrap();
    assert_eq!(
        calls.lines().count(),
        1,
        "gio was called for the replacement folder: {calls:?}"
    );
    let landed = calls.trim();
    assert_eq!(
        fs::read(storage.join("held").join(landed)).unwrap(),
        fs::read(source.join(landed)).unwrap()
    );
    assert!(fs::read_dir(&target).unwrap().next().is_none());
    assert_eq!(error.msg, "the destination folder moved during the copy");
    assert!(progress.partial.is_none());
}
