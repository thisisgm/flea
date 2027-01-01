// Regression checks for mount-identity ownership, sequence retirement, off-screen cache protection, and tag isolation.
use super::*;
use std::sync::atomic::AtomicBool;

#[test]
fn same_mount_point_replacement_discards_old_worker_and_cache_and_probes_new_share() {
    let sandbox = super::super::super::super::testdir::TestDir::new("fsinfo-same-point-remount");
    let mount_point = sandbox.path().join("share");
    let dir = mount_point.join("photos");
    std::fs::create_dir_all(&dir).unwrap();

    let body_a = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/a rw\n",
        mount_point.display()
    );
    let body_b = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n31 1 0:10 / {} rw - cifs //nas/b rw\n",
        mount_point.display()
    );
    let body_c = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n32 1 0:11 / {} rw - cifs //nas/c rw\n",
        mount_point.display()
    );
    let (mut fs, rx, entered_rx, release_tx, calls) = gated_fs(42, 999, dir.clone());

    let (info_a, class_a, _) = fs.answer_in(&dir, &body_a);
    assert!(info_a.is_none());
    assert_eq!(class_a, "network");
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("share-a worker must enter reader");

    // Remount //nas/b at the exact same mount point while share-a's worker is still held.
    let (info_b, class_b, _) = fs.answer_in(&dir, &body_b);
    assert!(info_b.is_none());
    assert_eq!(class_b, "network");

    release_tx.send(()).unwrap();
    let mut done_a = next_done(&rx);
    done_a.info = figures(999);
    done_a.tagable = false;
    assert!(
        fs.finish(done_a, &dir).is_none(),
        "obsolete //nas/a worker must be discarded once //nas/b replaces the mount point"
    );
    assert!(fs.tagable_shown(&dir), "obsolete //nas/a tag refusal must not apply to //nas/b");

    // Draining //nas/a must immediately dispatch the queued fresh probe for //nas/b even with base == done.dir.
    let mut done_b = next_done(&rx);
    done_b.tagable = false;
    assert_eq!(
        fs.finish(done_b, &dir).flatten().map(|i| i.free),
        Some(42),
        "fresh //nas/b probe must run and publish its own figures"
    );
    assert!(!fs.tagable(&dir, "network"), "real //nas/b refusal must be honored");
    assert_eq!(calls.load(Ordering::SeqCst), 2, "one probe for //nas/a and one fresh probe for //nas/b");

    // Warm cache and refusal on //nas/b must not be served after remounting //nas/c at the same path.
    let (info_c, class_c, _) = fs.answer_in(&dir, &body_c);
    assert_eq!(class_c, "network");
    assert!(info_c.is_none(), "warm cache from //nas/b must not answer for //nas/c at same mount point");
    assert!(fs.tagable(&dir, "network"), "refusal from //nas/b must not leak into //nas/c");
    let done_c = next_done(&rx);
    assert_eq!(fs.finish(done_c, &dir).flatten().map(|i| i.free), Some(42));
}

#[test]
fn local_interval_retires_inflight_slow_probe_even_when_returning_before_release() {
    let sandbox = super::super::super::super::testdir::TestDir::new("fsinfo-local-resurrect");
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

    let (_, class_a, _) = fs.answer_in(&link, &body);
    assert_eq!(class_a, "network");
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("slow probe must enter reader");

    // Intervening local answer at the same path retires the inflight slow sequence.
    repoint_symlink(&link, &local_dir);
    let (local_info, local_class, _) = fs.answer_in(&link, &body);
    assert_eq!(local_class, "");
    assert_eq!(local_info.map(|i| i.free), Some(12));

    // Return to the share BEFORE the old worker releases: it must not resurrect the retired sequence.
    repoint_symlink(&link, &net_dir);
    let (back_info, back_class, _) = fs.answer_in(&link, &body);
    assert_eq!(back_class, "network");
    assert!(back_info.is_none());

    release_tx.send(()).unwrap();
    let mut done_old = next_done(&rx);
    done_old.info = figures(999);
    done_old.tagable = false;
    assert!(
        fs.finish(done_old, &link).is_none(),
        "slow probe started before the local interval must be discarded even after returning to the share"
    );
    assert!(fs.tagable_shown(&link), "retired slow probe must not apply its tag refusal");

    // Draining the retired worker must dispatch a fresh slow probe for the returned share.
    let done_fresh = next_done(&rx);
    assert_eq!(
        fs.finish(done_fresh, &link).flatten().map(|i| i.free),
        Some(12),
        "fresh probe after retired worker drains must publish its figures"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3, "old slow probe, local read, and fresh slow probe");
}

#[test]
fn offscreen_stale_completion_never_overwrites_newer_cached_figures_or_tags() {
    let sandbox = super::super::super::super::testdir::TestDir::new("fsinfo-offscreen-order");
    let share_a = sandbox.path().join("share-a");
    let share_b = sandbox.path().join("share-b");
    let share_c = sandbox.path().join("share-c");
    let link = sandbox.path().join("files");
    std::fs::create_dir(&share_a).unwrap();
    std::fs::create_dir(&share_b).unwrap();
    std::fs::create_dir(&share_c).unwrap();
    repoint_symlink(&link, &share_a);

    let body = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n\
         30 1 0:9 / {} rw - cifs //nas/a rw\n\
         31 1 0:10 / {} rw - cifs //nas/b rw\n\
         32 1 0:11 / {} rw - cifs //nas/c rw\n",
        share_a.display(),
        share_b.display(),
        share_c.display()
    );
    let (events, rx) = crate::backend::events::channel();
    let (enter_a_tx, enter_a_rx) = mpsc::channel();
    let (rel_a_tx, rel_a_rx) = mpsc::channel();
    let (enter_c_tx, enter_c_rx) = mpsc::channel();
    let (rel_c_tx, rel_c_rx) = mpsc::channel();
    let gate_a = Arc::new(Mutex::new(Some(rel_a_rx)));
    let gate_c = Arc::new(Mutex::new(Some(rel_c_rx)));
    let link_for_a = link.clone();
    let c_match = share_c.clone();
    let reader: Reader = Arc::new(move |path: PathBuf| {
        if path == link_for_a {
            let g = gate_a.lock().unwrap().take();
            if let Some(g) = g {
                let _ = enter_a_tx.send(());
                let _ = g.recv_timeout(Duration::from_secs(5));
                return (figures(999), Some(0x65735546));
            }
        }
        if path == c_match {
            let g = gate_c.lock().unwrap().take();
            if let Some(g) = g {
                let _ = enter_c_tx.send(());
                let _ = g.recv_timeout(Duration::from_secs(5));
                return (figures(77), Some(0x65735546));
            }
        }
        (figures(42), Some(0x65735546))
    });
    let mut fs = gui(FsInfo::with_reader(events, reader));

    // Slow A at link (held) -> retarget to slow B at link -> finish B first with free=42, tagable=false.
    let _ = fs.answer_in(&link, &body);
    enter_a_rx.recv_timeout(Duration::from_secs(5)).expect("share-a worker must enter reader");
    repoint_symlink(&link, &share_b);
    let _ = fs.answer_in(&link, &body);
    let mut done_b = next_done(&rx);
    done_b.info = figures(42);
    done_b.tagable = false;
    assert_eq!(fs.finish(done_b, &link).flatten().map(|i| i.free), Some(42));
    assert!(!fs.tagable(&link, "network"));

    // Navigate to slow C (held), then finish stale A off-screen while on C.
    let _ = fs.answer_in(&share_c, &body);
    assert!(fs.tagable(&share_c, "network"));
    enter_c_rx.recv_timeout(Duration::from_secs(5)).expect("share-c worker must enter reader");
    rel_a_tx.send(()).unwrap();
    let mut done_a = next_done(&rx);
    done_a.info = figures(999);
    done_a.tagable = true;
    assert!(fs.finish(done_a, &share_c).is_none());

    // Return to B before C completes: cached 42 and tagable=false must survive intact.
    let (ret_info, ret_class, _) = fs.answer_in(&link, &body);
    assert_eq!(ret_class, "network");
    assert_eq!(ret_info.map(|i| i.free), Some(42), "stale off-screen A must not overwrite B's cache");
    assert!(!fs.tagable(&link, "network"), "stale off-screen A must not clear B's tag refusal");
    rel_c_tx.send(()).unwrap();
    let _ = next_done(&rx);
    let _ = next_done(&rx);

    // Timed-out probe on the same root followed by a newer cached probe must not overwrite cache off-screen.
    let sub = share_b.join("sub");
    std::fs::create_dir(&sub).unwrap();
    let (mut fs2, rx2, ent2, rel2, _) = gated_fs(42, 999, sub.clone());
    let _ = fs2.answer_in(&sub, &body);
    ent2.recv_timeout(Duration::from_secs(5)).expect("first sub worker must enter reader");
    fs2.inflight.get_mut(&share_b).unwrap().started =
        Instant::now().checked_sub(FSINFO_DEADLINE + Duration::from_secs(1)).unwrap();
    let _ = fs2.answer_in(&sub, &body);
    let done_new = next_done(&rx2);
    assert_eq!(fs2.finish(done_new, &sub).flatten().map(|i| i.free), Some(42));
    rel2.send(()).unwrap();
    let done_old = next_done(&rx2);
    assert!(fs2.finish(done_old, &share_c).is_none());
    let (after_info, _, _) = fs2.answer_in(&sub, &body);
    assert_eq!(after_info.map(|i| i.free), Some(42), "timed-out stale probe must not overwrite newer cache");
    let _ = next_done(&rx2);
}

#[test]
fn local_tag_refusal_does_not_leak_into_first_slow_mount_answer() {
    let sandbox = super::super::super::super::testdir::TestDir::new("fsinfo-local-to-slow-tags");
    let local_dir = sandbox.path().join("local");
    let net_dir = sandbox.path().join("net");
    let link = sandbox.path().join("files");
    std::fs::create_dir(&local_dir).unwrap();
    std::fs::create_dir(&net_dir).unwrap();
    repoint_symlink(&link, &local_dir);

    let body = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/media rw\n",
        net_dir.display()
    );
    let (events, rx) = crate::backend::events::channel();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate = Arc::new(Mutex::new(Some(release_rx)));
    let arm_gate = Arc::new(AtomicBool::new(false));
    let arm = Arc::clone(&arm_gate);
    let reader: Reader = Arc::new(move |_: PathBuf| {
        if arm.load(Ordering::SeqCst) {
            let g = gate.lock().unwrap().take();
            if let Some(g) = g {
                let _ = entered_tx.send(());
                let _ = g.recv_timeout(Duration::from_secs(5));
                return (figures(42), Some(0x65735546));
            }
        }
        (figures(12), Some(0xef53))
    });
    let mut fs = gui(FsInfo::with_reader(events, reader));

    // Seed a local refusal with FORCE_UNSUPPORTED only during the local tagable probe.
    let (local_info, local_class, _) = fs.answer_in(&link, &body);
    assert_eq!(local_class, "");
    assert_eq!(local_info.map(|i| i.free), Some(12));
    crate::backend::tags::FORCE_UNSUPPORTED.with(|f| f.set(true));
    let local_tagable = fs.tagable(&link, local_class);
    crate::backend::tags::FORCE_UNSUPPORTED.with(|f| f.set(false));
    assert!(!local_tagable, "local probe under FORCE_UNSUPPORTED must refuse tags");

    // Repeated local refresh still hits the cached local refusal without re-probing xattrs.
    let _ = fs.answer_in(&link, &body);
    assert!(!fs.tagable(&link, ""), "steady-state local refresh must keep cached local tag answer");

    // Switch same path onto CIFS and hold its first read: local refusal must not leak.
    arm_gate.store(true, Ordering::SeqCst);
    repoint_symlink(&link, &net_dir);
    let (slow_info, slow_class, _) = fs.answer_in(&link, &body);
    assert!(slow_info.is_none());
    assert_eq!(slow_class, "network");
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("cifs worker must enter reader");
    assert!(fs.tagable(&link, slow_class), "first held CIFS answer must start tagable=true, not reuse local refusal");
    assert!(fs.tagable_shown(&link));

    // A real CIFS tagable=false completion is still honored once the share answers.
    release_tx.send(()).unwrap();
    let mut done = next_done(&rx);
    done.tagable = false;
    assert_eq!(fs.finish(done, &link).flatten().map(|i| i.free), Some(42));
    assert!(!fs.tagable_shown(&link) && !fs.tagable(&link, "network"), "real CIFS tag refusal must be honored");
}

#[test]
fn same_point_timeout_replacement_coalesces_reloads_while_old_worker_is_held() {
    let sandbox = super::super::super::super::testdir::TestDir::new("fsinfo-timeout-coalesce");
    let mount_point = sandbox.path().join("share");
    let dir = mount_point.join("photos");
    std::fs::create_dir_all(&dir).unwrap();

    let body_a = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/a rw\n",
        mount_point.display()
    );
    let body_b = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n31 1 0:10 / {} rw - cifs //nas/b rw\n",
        mount_point.display()
    );
    let (mut fs, rx, entered_rx, release_tx, calls) = gated_fs(42, 999, dir.clone());

    let _ = fs.answer_in(&dir, &body_a);
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("share-a worker must enter reader");

    // Expire the hung slot and replace //nas/a with //nas/b at the same mount point while A stays blocked.
    fs.inflight.get_mut(&mount_point).unwrap().started =
        Instant::now().checked_sub(FSINFO_DEADLINE + Duration::from_secs(1)).unwrap();
    let _ = fs.answer_in(&dir, &body_b);
    let mut done_b = next_done(&rx);
    assert_eq!(done_b.seq, 2);

    // Reload on //nas/b before done_b finishes: must coalesce onto seq 2 with zero extra worker spawns.
    let _ = fs.answer_in(&dir, &body_b);
    done_b.info = figures(42);
    done_b.tagable = false;
    assert_eq!(
        fs.finish(done_b, &dir).flatten().map(|i| i.free),
        Some(42),
        "replacement //nas/b probe must publish after same-mount reload"
    );
    assert!(!fs.tagable(&dir, "network"), "real //nas/b refusal must be honored");
    assert_eq!(calls.load(Ordering::SeqCst), 2, "only hung A and coalesced replacement B should run");

    // Late displaced A arriving afterward must be discarded without touching B's cache or tag refusal.
    release_tx.send(()).unwrap();
    let mut done_a = next_done(&rx);
    done_a.info = figures(999);
    done_a.tagable = true;
    assert!(fs.finish(done_a, &dir).is_none());
    assert!(!fs.tagable(&dir, "network"));
    assert_eq!(fs.known.get(&dir).and_then(|k| k.info.as_ref()).map(|i| i.free), Some(42));
}

#[test]
fn known_stays_bounded_and_unrelated_local_answers_accumulate_no_state() {
    let sandbox = super::super::super::super::testdir::TestDir::new("fsinfo-bounded-state");
    let local_body = "1 0 0:30 / / rw - ext4 /dev/a rw\n";
    let (mut fs, rx, _) = counted(0, 7);

    // Unrelated local answers leave all slow-mount bookkeeping maps completely empty.
    for idx in 0..70 {
        let local_dir = sandbox.path().join(format!("local-{idx}"));
        std::fs::create_dir(&local_dir).unwrap();
        let (info, class, _) = fs.answer_in(&local_dir, local_body);
        assert_eq!(class, "");
        assert_eq!(info.map(|i| i.free), Some(7));
    }
    assert!(fs.inflight.is_empty());
    assert!(fs.waiting.is_empty());
    assert!(fs.known.is_empty());

    // Across 70 distinct slow folders, known stays strictly bounded at <= KNOWN_MAX and inflight drains to 0.
    for idx in 0..70 {
        let dir = share_dir(&format!("folder-{idx}"));
        let _ = fs.answer_in(&dir, "");
        let done = next_done(&rx);
        let _ = fs.finish(done, &dir);
        assert!(fs.known.len() <= KNOWN_MAX, "known exceeded cap at folder {idx}: {}", fs.known.len());
    }
    assert!(fs.inflight.is_empty());
    assert!(fs.waiting.is_empty());
    assert!(fs.known.len() <= KNOWN_MAX);
}
