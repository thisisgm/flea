// Paired regression tests: structured folded-merge failure classification when a legal folder
// name resembles an MTP cancellation warning, and bounded socket accept on fake gio early exit.
use super::{merge_policy_full, ModeGuard};
use crate::backend::collide::{
    cancelled as is_cancelled_msg, cancelled_without_failed_restore, CANCELLED, MTP_LEFTOVER,
};
use crate::backend::menu_actions::Selected;
use crate::backend::opsreq::{run_transfer_checked, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use flea::bytename::ExactText as _;
use std::env;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MTP_LIKE_TOP: &str =
    "cancelled. An incomplete copy may remain on the destination device for Photos";

const FAKE_MTP_GIO_DECODED: &str = r#"#!/usr/bin/env python3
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

const EARLY_EXIT_GIO: &str = "#!/usr/bin/env python3\nimport sys\nsys.exit(1)\n";

struct MtpOutcome {
    item_errs: Vec<String>,
    failed: usize,
    skipped: usize,
    cancelled: bool,
    retry: Vec<PathBuf>,
}

fn observed_names(dir: &Path, expected: usize) -> Vec<String> {
    let names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), expected, "expected {expected} children: {names:?}");
    names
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
    let _ = release_rx.recv_timeout(timeout);
    Ok(())
}

fn collect_merge_outcome(msgs: &[OpMsg]) -> MtpOutcome {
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
    MtpOutcome { item_errs, failed, skipped, cancelled, retry }
}

fn run_mtp_with_cancel(
    sock_path: &Path,
    src_top: &Path,
    dest: &Path,
    dst_top: &Path,
    id: usize,
) -> MtpOutcome {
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

    let policy = merge_policy_full(src_top, dest, dst_top, "replace");
    let meta = dest.metadata().unwrap();
    let selected = Selected::opened(&dest.exact_text(), (meta.dev(), meta.ino()));
    let checks = TransferChecks { selection: None, destination: Some(selected), collision: policy };
    let (tx, rx) = channel();
    run_transfer_checked(id, false, vec![src_top.exact_text().into_owned()], dest.to_path_buf(), cancel, tx, checks);
    done.store(true, Ordering::Release);
    let _ = release_tx.send(());
    watcher.join().unwrap().unwrap_or_else(|e| panic!("{e}"));

    let msgs: Vec<OpMsg> = rx.iter().collect();
    collect_merge_outcome(&msgs)
}

// Paired 1: a legal 77-byte folder name resembling the start of an MTP cancellation warning
// must still fail and queue retry once when an earlier sibling fails before MTP cancel, must not
// falsely set cancelled=true on an uncancelled failure, and must still take the isolated MTP
// skip arm when zero siblings failed.
#[test]
fn r9_folded_sibling_failure_with_mtp_like_folder_name_still_fails_and_retries() {
    const CHILD: &str = "FLEA_R9_MTP_LIKE_NAME_ROOT";
    if let Some(root) = env::var_os(CHILD) {
        let root = PathBuf::from(root);
        assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
        run_mtp_like_name_child(&root);
        return;
    }

    let sandbox = TestDir::new("r9-mtp-like-folder-name");
    let root = sandbox.path().canonicalize().unwrap();
    sandbox.script("gio", FAKE_MTP_GIO_DECODED);
    let path = env::var_os("PATH").unwrap_or_default();
    let path = env::join_paths(std::iter::once(root.clone()).chain(env::split_paths(&path)))
        .unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    let output = Command::new(env::current_exe().unwrap())
        .arg("--exact")
        .arg(format!(
            "{module}::r9_folded_sibling_failure_with_mtp_like_folder_name_still_fails_and_retries"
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

fn run_mtp_like_name_child(root: &Path) {
    assert_eq!(MTP_LIKE_TOP.len(), 77);

    // Case 1: 1 earlier sibling failure + mid-upload MTP cancel under MTP_LIKE_TOP.
    let dest = root.join("gvfs/mtp:host=Phone/Storage");
    let dst_top = dest.join(MTP_LIKE_TOP);
    let dst_locked = dst_top.join("locked");
    let src_top = root.join("src").join(MTP_LIKE_TOP);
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

    let sock_path = root.join("gio-ready-r9-main");
    fs::write(root.join("gio-sock-path"), sock_path.exact_text().as_ref()).unwrap();
    let run = run_mtp_with_cancel(&sock_path, &src_top, &dest, &dst_top, 301);

    let second_dst = dst_locked.join(second_name);
    let shown_second = second_dst.exact_text();
    assert!(run.cancelled, "cancelled must stay true on MTP cancel");
    assert_eq!(run.failed, 1, "sibling failure must keep failed=1: {:?}", run.item_errs);
    assert_eq!(run.skipped, 0, "sibling failure must keep skipped=0: {:?}", run.item_errs);
    assert_eq!(run.retry, vec![src_top.clone()], "top retry must be queued once");
    assert_eq!(run.item_errs.len(), 1, "expected one combined Item error: {:?}", run.item_errs);
    let err = &run.item_errs[0];
    assert!(
        cancelled_without_failed_restore(err),
        "fixture error must match string-only skip predicate to exercise structured flag: {err:?}"
    );
    assert!(
        err.contains(first_name) && err.contains("permission denied"),
        "Item error must preserve sibling permission failure ({first_name}): {err:?}"
    );
    assert!(
        err.contains(MTP_LEFTOVER) && err.contains(shown_second.as_ref()),
        "Item error must preserve MTP_LEFTOVER and shown path ({shown_second}): {err:?}"
    );
    assert!(!err.contains("/proc/self/fd/"), "Item error must respell held path: {err:?}");
    assert_eq!(fs::read(&second_dst).unwrap(), b"partial-upload");

    // Case 2: uncancelled sibling failure under MTP_LIKE_TOP keeps cancelled=false, failed=1, skipped=0.
    let dest_nc = root.join("local_dest");
    let dst_nc = dest_nc.join(MTP_LIKE_TOP);
    let dst_nc_locked = dst_nc.join("locked");
    let src_nc = root.join("src_nc").join(MTP_LIKE_TOP);
    let src_nc_locked = src_nc.join("locked");
    fs::create_dir_all(&dst_nc_locked).unwrap();
    fs::create_dir_all(&src_nc_locked).unwrap();
    let bad_nc = src_nc_locked.join("only.txt");
    fs::write(&bad_nc, "payload-nc").unwrap();
    fs::set_permissions(&bad_nc, fs::Permissions::from_mode(0o000)).unwrap();
    let _restore_nc = ModeGuard(bad_nc.clone());
    let policy_nc = merge_policy_full(&src_nc, &dest_nc, &dst_nc, "replace");
    let meta_nc = dest_nc.metadata().unwrap();
    let selected_nc = Selected::opened(&dest_nc.exact_text(), (meta_nc.dev(), meta_nc.ino()));
    let checks_nc = TransferChecks { selection: None, destination: Some(selected_nc), collision: policy_nc };
    let (tx_nc, rx_nc) = channel();
    let cancel_nc = Arc::new(AtomicBool::new(false));
    run_transfer_checked(302, false, vec![src_nc.exact_text().into_owned()], dest_nc.clone(), cancel_nc, tx_nc, checks_nc);
    let nc = collect_merge_outcome(&rx_nc.iter().collect::<Vec<_>>());
    assert!(!nc.cancelled, "uncancelled failure under MTP_LIKE_TOP must keep cancelled=false: {:?}", nc.item_errs);
    assert_eq!(nc.failed, 1);
    assert_eq!(nc.skipped, 0);
    assert_eq!(nc.retry, vec![src_nc.clone()]);
    assert_eq!(nc.item_errs.len(), 1);
    assert!(
        is_cancelled_msg(&nc.item_errs[0]),
        "uncancelled fixture error must match string-only cancelled predicate: {:?}",
        nc.item_errs[0]
    );

    // Case 3: isolated MTP skip control under MTP_LIKE_TOP (0 sibling failures).
    let dest_ctrl = root.join("gvfs/mtp:host=Phone/Control");
    let dst_ctrl = dest_ctrl.join(MTP_LIKE_TOP);
    let dst_ctrl_locked = dst_ctrl.join("locked");
    let src_ctrl = root.join("src_ctrl").join(MTP_LIKE_TOP);
    let src_ctrl_locked = src_ctrl.join("locked");
    fs::create_dir_all(&dst_ctrl_locked).unwrap();
    fs::create_dir_all(&src_ctrl_locked).unwrap();
    fs::write(src_ctrl_locked.join("only.txt"), "payload-only").unwrap();
    let sock_ctrl = root.join("gio-ready-r9-ctrl");
    fs::write(root.join("gio-sock-path"), sock_ctrl.exact_text().as_ref()).unwrap();
    let ctrl = run_mtp_with_cancel(&sock_ctrl, &src_ctrl, &dest_ctrl, &dst_ctrl, 303);
    let ctrl_dst = dst_ctrl_locked.join("only.txt");
    let expected_ctrl = format!("{CANCELLED}{MTP_LEFTOVER}{:?}.", ctrl_dst.exact_text().as_ref());
    assert!(ctrl.cancelled && ctrl.failed == 0 && ctrl.skipped == 1 && ctrl.retry.is_empty());
    assert_eq!(ctrl.item_errs, vec![expected_ctrl]);
}

// Paired 2: an immediately-exiting fake gio helper must make the R8 fake-gio test fail promptly
// instead of blocking forever on UnixListener::accept().
#[test]
fn r9_fake_gio_early_exit_fails_promptly_without_hanging() {
    let sandbox = TestDir::new("r9-gio-early-exit");
    let root = sandbox.path().canonicalize().unwrap();
    sandbox.script("gio", EARLY_EXIT_GIO);
    let path = env::var_os("PATH").unwrap_or_default();
    let path = env::join_paths(std::iter::once(root.clone()).chain(env::split_paths(&path)))
        .unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    let parent_mod = module.strip_suffix("::r9_tests").expect("r9_tests is sibling of r8_tests");
    let out_path = root.join("child.out");
    let err_path = root.join("child.err");

    let start = Instant::now();
    let mut child = Command::new(env::current_exe().unwrap())
        .arg("--exact")
        .arg(format!(
            "{parent_mod}::r8_tests::r8_cancel_mtp_upload_after_earlier_sibling_failure_preserves_leftover_warning"
        ))
        .current_dir(&root)
        .env("FLEA_R8_MTP_LEFTOVER_ROOT", &root)
        .env("XDG_RUNTIME_DIR", &root)
        .env("PATH", path)
        .stdout(Stdio::from(fs::File::create(&out_path).unwrap()))
        .stderr(Stdio::from(fs::File::create(&err_path).unwrap()))
        .spawn()
        .unwrap();

    let deadline = start + Duration::from_secs(3);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("r8 fake gio test hung past 3s deadline when gio exited early");
        }
        std::thread::sleep(Duration::from_millis(20));
    };

    let stdout = fs::read_to_string(&out_path).unwrap_or_default();
    let stderr = fs::read_to_string(&err_path).unwrap_or_default();
    let combined = format!("{stdout}\n{stderr}");
    assert!(!status.success(), "expected failure when fake gio exits early:\n{combined}");
    assert!(
        stdout.contains("1 failed"),
        "expected child --exact run to execute and fail 1 test:\n{combined}"
    );
    assert!(
        combined.contains("fake gio never connected before transfer finished"),
        "expected prompt readiness-handshake failure diagnostic, got:\n{combined}"
    );
}
