// Regression checks for discarding obsolete slow-mount FsInfo completions when a path retargets.
use super::*;
use std::sync::mpsc;
use std::sync::Mutex;

fn gated_fs(free_on_local: u64, free_on_slow: u64, slow_match: PathBuf) -> (FsInfo, Receiver<Event>, Receiver<()>, mpsc::Sender<()>, Arc<AtomicUsize>) {
    let (events, rx) = crate::backend::events::channel();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate = Arc::new(Mutex::new(Some(release_rx)));
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let reader: Reader = Arc::new(move |path: PathBuf| {
        seen.fetch_add(1, Ordering::SeqCst);
        if path == slow_match {
            let rx = gate.lock().unwrap().take();
            if let Some(rx) = rx {
                let _ = entered_tx.send(());
                let _ = rx.recv_timeout(Duration::from_secs(5));
                return (figures(free_on_slow), Some(0x65735546));
            }
        }
        (figures(free_on_local), Some(0xef53))
    });
    (gui(FsInfo::with_reader(events, reader)), rx, entered_rx, release_tx, calls)
}

fn repoint_symlink(link: &Path, target: &Path) {
    let _ = std::fs::remove_file(link);
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[test]
fn obsolete_slow_probe_is_discarded_after_same_path_retargets_to_local() {
    let sandbox = super::super::super::testdir::TestDir::new("fsinfo-retarget-local");
    let net_dir = sandbox.path().join("net");
    let local_dir = sandbox.path().join("local");
    let link = sandbox.path().join("files");
    std::fs::create_dir(&net_dir).unwrap();
    std::fs::create_dir(&local_dir).unwrap();
    repoint_symlink(&link, &net_dir);

    let body = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/media rw\n",
        net_dir.display()
    );
    let (mut fs, rx, entered_rx, release_tx, calls) = gated_fs(12, 999, link.clone());

    // Start slow network probe on /.../files while it points to the CIFS share.
    let (info, class, _) = fs.answer_in(&link, &body);
    assert!(info.is_none());
    assert_eq!(class, "network");
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("slow probe worker must enter reader");

    // Retarget /.../files onto local storage and reload before the slow probe finishes.
    repoint_symlink(&link, &local_dir);
    let (local_info, local_class, _) = fs.answer_in(&link, &body);
    assert_eq!(local_class, "", "retargeted path must answer local class synchronously");
    assert_eq!(local_info.map(|i| i.free), Some(12), "retargeted path must return local figures");

    // Release the obsolete slow probe with changed figures and tagable=false; finish must discard it.
    release_tx.send(()).unwrap();
    let mut done = next_done(&rx);
    done.info = figures(999);
    done.tagable = false;
    assert!(
        fs.finish(done, &link).is_none(),
        "obsolete slow-mount completion must be discarded before dispatch once local answer superseded the path"
    );
    assert!(
        fs.tagable_shown(&link),
        "obsolete slow-mount completion must not corrupt tagable_shown for the local folder"
    );

    // Retargeting back to the share later must not surface stale figures from the discarded probe.
    repoint_symlink(&link, &net_dir);
    let (retargeted_info, retargeted_class, _) = fs.answer_in(&link, &body);
    assert_eq!(retargeted_class, "network");
    assert!(retargeted_info.is_none(), "discarded slow probe must not leak figures into known");
    let _ = next_done(&rx);
    assert_eq!(calls.load(Ordering::SeqCst), 3, "only the first slow probe, local read, and fresh retarget probe should run");
}

#[test]
fn obsolete_slow_probe_is_discarded_after_retarget_to_another_slow_mount() {
    let sandbox = super::super::super::testdir::TestDir::new("fsinfo-retarget-slow");
    let share_a = sandbox.path().join("share-a");
    let share_b = sandbox.path().join("share-b");
    let link = sandbox.path().join("files");
    std::fs::create_dir(&share_a).unwrap();
    std::fs::create_dir(&share_b).unwrap();
    repoint_symlink(&link, &share_a);

    let body = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n\
         30 1 0:9 / {} rw - cifs //nas/a rw\n\
         31 1 0:10 / {} rw - cifs //nas/b rw\n",
        share_a.display(),
        share_b.display()
    );
    let (mut fs, rx, entered_rx, release_tx, _) = gated_fs(42, 999, link.clone());

    let (_, class_a, _) = fs.answer_in(&link, &body);
    assert_eq!(class_a, "network");
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("share-a worker must enter reader");

    // Retarget to share-b; its probe completes immediately while share-a is still blocked.
    repoint_symlink(&link, &share_b);
    let (_, class_b, _) = fs.answer_in(&link, &body);
    assert_eq!(class_b, "network");
    let done_b = next_done(&rx);
    assert_eq!(done_b.root, share_b);

    // Release share-a late: its obsolete completion must be ignored, while share-b publishes.
    release_tx.send(()).unwrap();
    let mut done_a = next_done(&rx);
    assert_eq!(done_a.root, share_a);
    done_a.info = figures(999);
    done_a.tagable = false;
    assert!(
        fs.finish(done_a, &link).is_none(),
        "obsolete share-a completion must be discarded once share-b is active"
    );
    assert!(fs.tagable_shown(&link), "obsolete share-a tag refusal must not apply to share-b");
    assert_eq!(
        fs.finish(done_b, &link).flatten().map(|i| i.free),
        Some(42),
        "active share-b probe must publish its figures"
    );
}

#[test]
fn still_current_slow_mount_publishes_figures_across_same_mount_reload_while_inflight() {
    let sandbox = super::super::super::testdir::TestDir::new("fsinfo-same-slow");
    let share = sandbox.path().join("share");
    let link = sandbox.path().join("files");
    std::fs::create_dir(&share).unwrap();
    repoint_symlink(&link, &share);

    let body = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/media rw\n",
        share.display()
    );
    let (mut fs, rx, entered_rx, release_tx, _) = gated_fs(77, 55, link.clone());

    let (first_info, first_class, _) = fs.answer_in(&link, &body);
    assert!(first_info.is_none());
    assert_eq!(first_class, "network");
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("slow probe worker must enter reader");

    // Reload the same slow mount while the first statfs is still inflight.
    let (reload_info, reload_class, _) = fs.answer_in(&link, &body);
    assert!(reload_info.is_none());
    assert_eq!(reload_class, "network");

    release_tx.send(()).unwrap();
    let done = next_done(&rx);
    assert_eq!(
        fs.finish(done, &link).flatten().map(|i| i.free),
        Some(55),
        "still-current slow mount must publish figures after same-mount reload while inflight"
    );

    // A later reload on the same still-current slow mount publishes updated figures cleanly.
    let (cached_info, _, _) = fs.answer_in(&link, &body);
    assert_eq!(cached_info.map(|i| i.free), Some(55));
    let done2 = next_done(&rx);
    assert_eq!(
        fs.finish(done2, &link).flatten().map(|i| i.free),
        Some(77),
        "subsequent probe on still-current slow mount must publish changed figures"
    );
}

#[test]
fn waiting_slow_mount_never_re_refreshes_after_local_answer() {
    let sandbox = super::super::super::testdir::TestDir::new("fsinfo-wait-local");
    let net_dir = sandbox.path().join("net");
    let a = net_dir.join("a");
    let b = net_dir.join("b");
    let local_dir = sandbox.path().join("local");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::create_dir(&local_dir).unwrap();

    let body = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/media rw\n",
        net_dir.display()
    );
    let (mut fs, rx, entered_rx, release_tx, calls) = gated_fs(12, 99, a.clone());

    let _ = fs.answer_in(&a, &body);
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("slow probe worker must enter reader");
    // Queue a waiting entry on the same slow root, then supersede with a local answer.
    let _ = fs.answer_in(&b, &body);
    let (_, local_class, _) = fs.answer_in(&local_dir, &body);
    assert_eq!(local_class, "");

    release_tx.send(()).unwrap();
    let done = next_done(&rx);
    assert!(fs.finish(done, &b).is_none());
    assert!(
        rx.recv_timeout(Duration::from_millis(80)).is_err(),
        "stale waiting entry must not re-trigger a slow refresh after a local answer superseded it"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2, "only the first slow probe and local answer should run");
}

#[path = "fsinforeq_retarget_b_tests.rs"]
mod mount_identity_tests;

#[path = "fsinforeq_retarget_c_tests.rs"]
mod retirement_tests;
