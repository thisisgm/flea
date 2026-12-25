//! Regression tests for the process-wide MAX_INFLIGHT cap and mount-identity inflight keying.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Condvar;

fn id(mount_id: &str, dev: &str) -> MountIdentity {
    MountIdentity {
        mount_id: mount_id.into(),
        dev: dev.into(),
    }
}

fn outcomes(probes: Vec<MountProbe>) -> Vec<(String, ProbeOutcome)> {
    probes
        .into_iter()
        .map(|probe| (probe.path, probe.outcome))
        .collect()
}

#[test]
fn inflight_cap_returns_pending_without_spawning_and_frees_slots_after_completion() {
    let mut mountinfo = String::new();
    let mut blocked_paths = Vec::new();
    for index in 0..(MAX_INFLIGHT + 2) {
        let mount = format!("/mnt/cap{index}");
        mountinfo.push_str(&format!(
            "{} 1 8:{index} / {mount} rw shared:1 - ext4 /dev/sd{index} rw\n",
            100 + index
        ));
        if index < MAX_INFLIGHT {
            blocked_paths.push(mount);
        }
    }
    let extra_paths = vec![
        format!("/mnt/cap{MAX_INFLIGHT}"),
        format!("/mnt/cap{}", MAX_INFLIGHT + 1),
    ];

    let inflight = Arc::new(Mutex::new(HashMap::new()));
    let gate = Arc::new((Mutex::new(0usize), Condvar::new()));
    let calls = Arc::new(AtomicUsize::new(0));
    let gate_ref = Arc::clone(&gate);
    let calls_ref = Arc::clone(&calls);
    let reader: BlocksReader = Arc::new(move |path| {
        calls_ref.fetch_add(1, Ordering::SeqCst);
        let (lock, cv) = &*gate_ref;
        let mut state = lock.lock().unwrap();
        if path
            .to_str()
            .and_then(|p| p.strip_prefix("/mnt/cap"))
            .and_then(|n| n.parse::<usize>().ok())
            .is_some_and(|n| n < MAX_INFLIGHT)
        {
            while *state == 0 {
                state = cv.wait(state).unwrap();
            }
        }
        Some((250, 1000))
    });

    let first = read_mounted_usages_with(
        &blocked_paths,
        &mountinfo,
        Duration::from_millis(30),
        Arc::clone(&inflight),
        Arc::clone(&reader),
    );
    assert!(first.iter().all(|p| p.outcome == ProbeOutcome::Pending));
    let wait_started = Instant::now() + Duration::from_secs(1);
    while calls.load(Ordering::SeqCst) < MAX_INFLIGHT && Instant::now() < wait_started {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(calls.load(Ordering::SeqCst), MAX_INFLIGHT);
    assert_eq!(inflight.lock().unwrap().len(), MAX_INFLIGHT);

    let start = Instant::now();
    let capped = read_mounted_usages_with(
        &extra_paths,
        &mountinfo,
        Duration::from_millis(400),
        Arc::clone(&inflight),
        Arc::clone(&reader),
    );
    assert!(start.elapsed() < Duration::from_millis(200));
    assert_eq!(
        outcomes(capped),
        vec![
            (extra_paths[0].clone(), ProbeOutcome::Pending),
            (extra_paths[1].clone(), ProbeOutcome::Pending),
        ]
    );
    assert_eq!(calls.load(Ordering::SeqCst), MAX_INFLIGHT);
    assert_eq!(inflight.lock().unwrap().len(), MAX_INFLIGHT);

    {
        let (lock, cv) = &*gate;
        *lock.lock().unwrap() = 1;
        cv.notify_all();
    }
    let drain_deadline = Instant::now() + Duration::from_secs(1);
    while !inflight.lock().unwrap().is_empty() && Instant::now() < drain_deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(inflight.lock().unwrap().is_empty());

    let recovered = read_mounted_usages_with(
        &extra_paths,
        &mountinfo,
        Duration::from_millis(200),
        Arc::clone(&inflight),
        Arc::clone(&reader),
    );
    assert_eq!(
        outcomes(recovered),
        vec![
            (
                extra_paths[0].clone(),
                ProbeOutcome::Usage(DriveUsage::from_percent(75))
            ),
            (
                extra_paths[1].clone(),
                ProbeOutcome::Usage(DriveUsage::from_percent(75))
            ),
        ]
    );
    assert_eq!(calls.load(Ordering::SeqCst), MAX_INFLIGHT + 2);
}

#[test]
fn replacement_mount_at_same_path_does_not_join_blocked_old_probe() {
    let old_mountinfo =
        "36 22 8:17 / /run/media/gm/NTFS rw,nosuid,nodev shared:3 - fuseblk /dev/sdb1 rw\n";
    let new_mountinfo =
        "48 22 8:33 / /run/media/gm/NTFS rw,nosuid,nodev shared:4 - ext4 /dev/sdc1 rw\n";
    let inflight = Arc::new(Mutex::new(HashMap::new()));
    let gate = Arc::new((Mutex::new(0usize), Condvar::new()));
    let calls = Arc::new(AtomicUsize::new(0));
    let gate_ref = Arc::clone(&gate);
    let calls_ref = Arc::clone(&calls);
    let reader: BlocksReader = Arc::new(move |_| {
        let nth = calls_ref.fetch_add(1, Ordering::SeqCst);
        if nth == 0 {
            let (lock, cv) = &*gate_ref;
            let mut state = lock.lock().unwrap();
            while *state == 0 {
                state = cv.wait(state).unwrap();
            }
            return Some((100, 1000));
        }
        Some((750, 1000))
    });

    let paths = vec!["/run/media/gm/NTFS".into()];
    let first = read_mounted_usages_with(
        &paths,
        old_mountinfo,
        Duration::from_millis(30),
        Arc::clone(&inflight),
        Arc::clone(&reader),
    );
    assert_eq!(
        first,
        vec![MountProbe {
            path: "/run/media/gm/NTFS".into(),
            mount: Some(id("36", "8:17")),
            outcome: ProbeOutcome::Pending,
        }]
    );

    // Replacement drive at the same mount point has a new (mount_id, dev) and probes independently.
    let second = read_mounted_usages_with(
        &paths,
        new_mountinfo,
        Duration::from_millis(200),
        Arc::clone(&inflight),
        Arc::clone(&reader),
    );
    assert_eq!(
        second,
        vec![MountProbe {
            path: "/run/media/gm/NTFS".into(),
            mount: Some(id("48", "8:33")),
            outcome: ProbeOutcome::Usage(DriveUsage::from_percent(25)),
        }]
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(inflight
        .lock()
        .unwrap()
        .contains_key(&(id("36", "8:17"), PathBuf::from("/run/media/gm/NTFS"))));

    let (lock, cv) = &*gate;
    *lock.lock().unwrap() = 1;
    cv.notify_all();
    let deadline = Instant::now() + Duration::from_secs(1);
    while !inflight.lock().unwrap().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(inflight.lock().unwrap().is_empty());
}
