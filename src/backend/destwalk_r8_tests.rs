// Paired regression tests: preserving non-plain cancellation recovery warnings (MTP_LEFTOVER and
// STILL_IN_TRASH) separately from the 3-slot sibling failure summary in Counts::finish_merge.
use super::super::SYMLINK_REFUSED;
use super::{merge_policy_full, Guard, ModeGuard};
use crate::backend::collide::{CANCELLED, MTP_LEFTOVER, STILL_IN_TRASH};
use crate::backend::copyfile::test_before_folder_open;
use crate::backend::hometrash::set_test_trash_root;
use crate::backend::menu_actions::Selected;
use crate::backend::mergeapply::Counts;
use crate::backend::opsreq::{run_transfer_checked, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::trash;
use crate::backend::undo::Step;
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::env;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

const FAKE_MTP_GIO: &str = r#"#!/usr/bin/env python3
from pathlib import Path
import socket
import sys
from urllib.parse import unquote

target = Path('gvfs/mtp:host=Phone') / unquote(sys.argv[-1].removeprefix('mtp://Phone/'))
target.write_bytes(b'partial-upload')
sock = Path('gio-sock-path').read_text().strip()
with socket.socket(socket.AF_UNIX) as conn:
    conn.settimeout(10)
    conn.connect(sock)
    conn.sendall(b'R')
    try:
        conn.recv(1)
    except OSError:
        pass
"#;

fn observed_names(dir: &Path, expected: usize) -> Vec<String> {
    let names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), expected, "expected {expected} children: {names:?}");
    names
}

// Paired 1: earlier sibling failure plus mid-upload cancel on a held MTP destination keeps both
// the sibling permission error and the second child's shown path + MTP_LEFTOVER warning.
#[test]
fn r8_cancel_mtp_upload_after_earlier_sibling_failure_preserves_leftover_warning() {
    const CHILD: &str = "FLEA_R8_MTP_LEFTOVER_ROOT";
    if let Some(root) = env::var_os(CHILD) {
        let root = PathBuf::from(root);
        assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
        run_mtp_leftover_child(&root);
        return;
    }

    let sandbox = TestDir::new("r8-mtp-leftover-merge");
    let root = sandbox.path().canonicalize().unwrap();
    sandbox.script("gio", FAKE_MTP_GIO);
    let path = env::var_os("PATH").unwrap_or_default();
    let path = env::join_paths(std::iter::once(root.clone()).chain(env::split_paths(&path)))
        .unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    let output = Command::new(env::current_exe().unwrap())
        .arg("--exact")
        .arg(format!(
            "{module}::r8_cancel_mtp_upload_after_earlier_sibling_failure_preserves_leftover_warning"
        ))
        .current_dir(&root)
        .env(CHILD, &root)
        .env("XDG_RUNTIME_DIR", &root)
        .env("PATH", path)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("1 passed") && !stdout.contains("0 passed"),
        "expected child --exact run to execute 1 test:\n{stdout}\n{stderr}"
    );
}

struct MtpRun {
    item_errs: Vec<String>,
    failed: usize,
    skipped: usize,
    cancelled: bool,
    retry: Vec<PathBuf>,
}

fn wait_for_gio_ready(
    listener: UnixListener,
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    release_rx: Receiver<()>,
    timeout: Duration,
) -> Result<(), String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("failed to set listener nonblocking: {e}"))?;
    let deadline = Instant::now() + timeout;
    let mut conn = loop {
        match listener.accept() {
            Ok((conn, _)) => break conn,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if done.load(Ordering::Acquire) {
                    return Err("fake gio never connected before transfer finished".into());
                }
                if Instant::now() >= deadline {
                    cancel.store(true, Ordering::Relaxed);
                    return Err("timed out waiting for fake gio connection".into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => {
                cancel.store(true, Ordering::Relaxed);
                return Err(format!("fake gio accept failed: {e}"));
            }
        }
    };
    conn.set_nonblocking(false)
        .map_err(|e| format!("failed to set accepted socket blocking: {e}"))?;
    conn.set_read_timeout(Some(timeout))
        .map_err(|e| format!("failed to set accepted socket read timeout: {e}"))?;
    let mut ready = [0u8; 1];
    if let Err(e) = conn.read_exact(&mut ready) {
        cancel.store(true, Ordering::Relaxed);
        return Err(format!("fake gio closed before sending readiness byte: {e}"));
    }
    if &ready != b"R" {
        cancel.store(true, Ordering::Relaxed);
        return Err(format!("unexpected fake gio readiness byte: {ready:?}"));
    }
    cancel.store(true, Ordering::Relaxed);
    // Keep the accepted connection alive until transfer returns so fake gio stays alive until killed.
    let _ = release_rx.recv_timeout(timeout);
    Ok(())
}

fn run_mtp_with_cancel_on_gio(
    sock_path: &Path,
    src_top: &Path,
    dest: &Path,
    trip_dst: &Path,
    id: usize,
) -> MtpRun {
    let listener = UnixListener::bind(sock_path).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let (release_tx, release_rx) = channel::<()>();
    let watcher = {
        let cancel = Arc::clone(&cancel);
        let done = Arc::clone(&done);
        std::thread::spawn(move || {
            wait_for_gio_ready(listener, cancel, done, release_rx, Duration::from_secs(10))
        })
    };

    let policy = merge_policy_full(src_top, dest, trip_dst, "replace");
    let meta = dest.metadata().unwrap();
    let selected = Selected::opened(&dest.exact_text(), (meta.dev(), meta.ino()));
    let checks = TransferChecks { selection: None, destination: Some(selected), collision: policy };
    let (tx, rx) = channel();
    run_transfer_checked(id, false, vec![src_top.exact_text().into_owned()], dest.to_path_buf(), cancel, tx, checks);
    done.store(true, Ordering::Release);
    let _ = release_tx.send(());
    watcher.join().unwrap().unwrap_or_else(|e| panic!("{e}"));

    let msgs: Vec<OpMsg> = rx.iter().collect();
    let item_errs: Vec<String> = msgs
        .iter()
        .filter_map(|m| match m {
            OpMsg::Item { ok: false, err, .. } => Some(err.clone()),
            _ => None,
        })
        .collect();
    let (failed, skipped, cancelled, retry) = msgs
        .iter()
        .find_map(|m| match m {
            OpMsg::MergeDone { failed, skipped, cancelled, retry, .. } => {
                Some((*failed, *skipped, *cancelled, retry.iter().map(|(p, _)| p.clone()).collect()))
            }
            _ => None,
        })
        .expect("MergeDone emitted");
    MtpRun { item_errs, failed, skipped, cancelled, retry }
}

fn run_mtp_leftover_child(root: &Path) {
    let dest = root.join("gvfs/mtp:host=Phone/Storage");
    let trip_dst = dest.join("trip");
    let dst_locked = trip_dst.join("locked");
    let src_top = root.join("src/trip");
    let src_locked = src_top.join("locked");
    fs::create_dir_all(&dst_locked).unwrap();
    fs::create_dir_all(&src_locked).unwrap();
    fs::write(src_locked.join("a.txt"), "payload-for-a").unwrap();
    fs::write(src_locked.join("b.txt"), "payload-for-b").unwrap();
    let names = observed_names(&src_locked, 2);
    let (first_name, second_name) = (&names[0], &names[1]);

    let first_src = src_locked.join(first_name);
    fs::set_permissions(&first_src, fs::Permissions::from_mode(0o000)).unwrap();
    let _restore_first = ModeGuard(first_src.clone());
    assert!(fs::File::open(&first_src).is_err(), "unprivileged owner cannot open 0000 file");

    let sock_path = root.join("gio-ready-main");
    fs::write(root.join("gio-sock-path"), sock_path.exact_text().as_ref()).unwrap();
    let run = run_mtp_with_cancel_on_gio(&sock_path, &src_top, &dest, &trip_dst, 201);

    let second_dst = dst_locked.join(second_name);
    let shown_second = second_dst.exact_text();
    assert!(run.cancelled, "cancelled must stay true on MTP cancel");
    assert_eq!(run.failed, 1, "earlier sibling failure must keep failed=1: {:?}", run.item_errs);
    assert_eq!(run.skipped, 0, "earlier sibling failure must keep skipped=0: {:?}", run.item_errs);
    assert_eq!(run.retry, vec![src_top.clone()], "retry must name failed top folder");
    assert_eq!(run.item_errs.len(), 1, "expected one combined Item error: {:?}", run.item_errs);
    let err = &run.item_errs[0];
    assert!(
        err.contains(first_name) && err.contains("permission denied"),
        "Item error must keep first child permission failure ({first_name}): {err:?}"
    );
    assert!(
        err.contains(MTP_LEFTOVER) && err.contains(shown_second.as_ref()),
        "Item error must keep MTP_LEFTOVER and shown path ({shown_second}): {err:?}"
    );
    assert!(!err.contains("/proc/self/fd/"), "Item error must respell held path: {err:?}");
    assert_eq!(fs::read(&second_dst).unwrap(), b"partial-upload");

    // Control without earlier sibling failure: isolated MTP cancel keeps failed=0, skipped=1,
    // empty retry, and the exact original MTP_LEFTOVER message with the shown path.
    let dest_ctrl = root.join("gvfs/mtp:host=Phone/Control");
    let trip_ctrl = dest_ctrl.join("trip");
    let dst_ctrl_locked = trip_ctrl.join("locked");
    let src_ctrl = root.join("src_ctrl/trip");
    let src_ctrl_locked = src_ctrl.join("locked");
    fs::create_dir_all(&dst_ctrl_locked).unwrap();
    fs::create_dir_all(&src_ctrl_locked).unwrap();
    fs::write(src_ctrl_locked.join("only.txt"), "payload-only").unwrap();
    let sock_ctrl = root.join("gio-ready-ctrl");
    fs::write(root.join("gio-sock-path"), sock_ctrl.exact_text().as_ref()).unwrap();
    let ctrl = run_mtp_with_cancel_on_gio(&sock_ctrl, &src_ctrl, &dest_ctrl, &trip_ctrl, 202);
    let ctrl_dst = dst_ctrl_locked.join("only.txt");
    let expected_ctrl = format!("{CANCELLED}{MTP_LEFTOVER}{:?}.", ctrl_dst.exact_text().as_ref());
    assert!(ctrl.cancelled && ctrl.failed == 0 && ctrl.skipped == 1 && ctrl.retry.is_empty());
    assert_eq!(ctrl.item_errs, vec![expected_ctrl]);
}

// Paired 2: three earlier sibling failures plus a fourth child cancelling with failed put-back
// (STILL_IN_TRASH) must keep all 3 failures AND the explicit STILL_IN_TRASH warning and restore
// cause (never truncated into "and 1 more"), plus retained Step::Trashed, cancelled=true, failed=1,
// and retry for the top.
#[test]
fn r8_cancel_fourth_child_failed_put_back_not_truncated_by_three_sibling_failures() {
    let _g = Guard;
    let d = TestDir::new("r8-three-failures-plus-still-in-trash");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash.clone()));
    let dest = d.dir("dest").canonicalize().unwrap();
    let trip_dst = d.dir("dest/trip").canonicalize().unwrap();
    let dst_locked = d.dir("dest/trip/locked");
    let dst_other = d.dir("dest/trip/other");
    let dst_aside = trip_dst.join("aside");
    let src_top = d.dir("src/trip");
    let src_locked = d.dir("src/trip/locked");
    for name in ["a", "b", "c", "d"] {
        d.dir(&format!("src/trip/locked/{name}"));
        d.file(&format!("src/trip/locked/{name}/inner.txt"), "payload");
    }
    let names = observed_names(&src_locked, 4);
    let (n0, n1, n2, n3) = (&names[0], &names[1], &names[2], &names[3]);

    let mut guards = Vec::new();
    for bad in [n0, n1, n2] {
        let p = src_locked.join(bad);
        fs::set_permissions(&p, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(fs::read_dir(&p).is_err(), "unprivileged owner cannot read 0000 dir");
        guards.push(ModeGuard(p));
    }
    let fourth_dst = dst_locked.join(n3);
    fs::write(&fourth_dst, "original target bytes").unwrap();

    let policy = merge_policy_full(&src_top, &dest, &trip_dst, "replace");
    let meta = dest.metadata().unwrap();
    let selected = Selected::opened(&dest.exact_text(), (meta.dev(), meta.ino()));
    let checks = TransferChecks { selection: None, destination: Some(selected), collision: policy };
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_hook = Arc::clone(&cancel);
    let swap_locked = dst_locked.clone();
    let swap_aside = dst_aside.clone();
    let swap_other = dst_other.clone();
    test_before_folder_open(move |_| {
        fs::rename(&swap_locked, &swap_aside).unwrap();
        symlink(&swap_other, &swap_locked).unwrap();
        cancel_hook.store(true, Ordering::Relaxed);
    });

    run_transfer_checked(203, false, vec![src_top.exact_text().into_owned()], dest.clone(), cancel, tx, checks);
    drop(guards);

    let msgs: Vec<OpMsg> = rx.iter().collect();
    let item_errs: Vec<String> = msgs
        .iter()
        .filter_map(|m| match m {
            OpMsg::Item { ok: false, err, .. } => Some(err.clone()),
            _ => None,
        })
        .collect();
    let done = msgs
        .iter()
        .find_map(|m| match m {
            OpMsg::MergeDone { ok, failed, skipped, cancelled, entry, retry, .. } => {
                Some((*ok, *failed, *skipped, *cancelled, entry, retry))
            }
            _ => None,
        })
        .expect("MergeDone emitted");

    assert!(done.3, "cancelled must stay true: {done:?}");
    assert_eq!(done.1, 1, "failed must be 1: {done:?}");
    assert_eq!(done.5.len(), 1, "retry must contain failed top: {done:?}");
    assert_eq!(done.5[0].0, src_top);
    assert_eq!(item_errs.len(), 1, "expected one combined Item error: {item_errs:?}");
    let err = &item_errs[0];
    for bad in [n0, n1, n2] {
        assert!(
            err.contains(bad) && err.contains("permission denied"),
            "Item error must keep earlier sibling failure {bad}: {err:?}"
        );
    }
    assert!(
        err.contains(STILL_IN_TRASH) && err.contains(SYMLINK_REFUSED),
        "Item error must keep STILL_IN_TRASH and restore cause without truncation: {err:?}"
    );
    assert!(!err.contains("and 1 more"), "recovery warning must not be hidden behind 'and 1 more': {err:?}");
    assert_eq!(fs::read_dir(&dst_other).unwrap().count(), 0, "symlink target untouched");
    assert_eq!(fs::read_dir(home_trash.join("files")).unwrap().count(), 1, "original kept in Trash");

    let trashed: Vec<_> = done
        .4
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::Trashed(entry) => Some(entry),
            _ => None,
        })
        .collect();
    assert_eq!(trashed.len(), 1, "Step::Trashed must be retained: {:?}", done.4.steps);
    assert_eq!(trashed[0].original, fourth_dst, "Step::Trashed keeps shown path");

    // Swapping the real folder back lets undo restore the trashed original cleanly.
    fs::remove_file(&dst_locked).unwrap();
    fs::rename(&dst_aside, &dst_locked).unwrap();
    trash::restore(trashed[0]).expect("restores cleanly once real folder is back");
    assert_eq!(fs::read_to_string(&fourth_dst).unwrap(), "original target bytes");
    assert_eq!(fs::read_dir(home_trash.join("files")).unwrap().count(), 0);

    // Direct finish_merge check: 4 ordinary failures + STILL_IN_TRASH keeps cap ("and 1 more")
    // AND appends the recovery warning once at the end.
    let mut counts = Counts::default();
    counts.failed.extend(["f1: e1", "f2: e2", "f3: e3", "f4: e4"].map(str::to_string));
    let warn = format!("{CANCELLED}{STILL_IN_TRASH} ({SYMLINK_REFUSED})");
    let combined = counts
        .finish_merge(
            0,
            &trip_dst,
            Err(FleaError { where_: "copy".into(), path: String::new(), msg: warn.clone() }),
            true,
        )
        .unwrap_err();
    assert!(counts.cancelled);
    assert_eq!(combined.msg, format!("f1: e1; f2: e2; f3: e3; and 1 more; {warn}"));
}
