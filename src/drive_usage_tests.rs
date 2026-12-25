use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Barrier;

const SAMPLE_MOUNTINFO: &str = "22 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
35 22 8:1 / /run/media/gm/USB rw,nosuid,nodev shared:2 - vfat /dev/sda1 rw
36 22 8:17 / /run/media/gm/NTFS rw,nosuid,nodev shared:3 - fuseblk /dev/sdb1 rw
37 22 0:45 / /mnt/nas rw,relatime shared:4 - nfs4 10.0.0.2:/share rw
38 22 0:46 / /run/user/1000/gvfs rw,nosuid,nodev shared:5 - fuse.gvfsd-fuse gvfsd-fuse rw
39 22 8:33 / /mnt/stacked rw,relatime shared:6 - ext4 /dev/sdc1 rw
40 39 0:47 / /mnt/stacked rw,relatime shared:7 - cifs //nas/pub rw
41 22 0:48 / /mnt/auto rw,relatime shared:8 - autofs systemd-1 rw
";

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
fn skips_stale_unmounted_network_gvfs_autofs_and_network_stacked_mounts() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let calls_ref = Arc::clone(&calls);
    let seen_ref = Arc::clone(&seen);
    let paths = vec![
        "/".into(),
        "/run/media/gm/USB".into(),
        "/run/media/gm/STALE_UNMOUNTED".into(),
        "/mnt/nas".into(),
        "/run/user/1000/gvfs".into(),
        "/mnt/stacked".into(),
        "/mnt/auto".into(),
        "".into(),
    ];
    let out = read_mounted_usages_with(
        &paths,
        SAMPLE_MOUNTINFO,
        Duration::from_millis(200),
        Arc::new(Mutex::new(HashMap::new())),
        Arc::new(move |path| {
            calls_ref.fetch_add(1, Ordering::SeqCst);
            seen_ref.lock().unwrap().push(path.display().to_string());
            Some((400, 1000))
        }),
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let mut probed = seen.lock().unwrap().clone();
    probed.sort();
    assert_eq!(
        probed,
        vec!["/".to_string(), "/run/media/gm/USB".to_string()]
    );
    assert_eq!(
        outcomes(out),
        vec![
            (
                "/".into(),
                ProbeOutcome::Usage(DriveUsage::from_percent(60))
            ),
            (
                "/run/media/gm/USB".into(),
                ProbeOutcome::Usage(DriveUsage::from_percent(60))
            ),
            (
                "/run/media/gm/STALE_UNMOUNTED".into(),
                ProbeOutcome::Unavailable
            ),
            ("/mnt/nas".into(), ProbeOutcome::Unavailable),
            ("/run/user/1000/gvfs".into(), ProbeOutcome::Unavailable),
            ("/mnt/stacked".into(), ProbeOutcome::Unavailable),
            ("/mnt/auto".into(), ProbeOutcome::Unavailable),
            ("".into(), ProbeOutcome::Unavailable),
        ]
    );
}

#[test]
fn healthy_fuseblk_mount_reports_usage_off_thread() {
    let paths = vec!["/run/media/gm/NTFS".into()];
    let out = read_mounted_usages_with(
        &paths,
        SAMPLE_MOUNTINFO,
        Duration::from_millis(200),
        Arc::new(Mutex::new(HashMap::new())),
        Arc::new(|_| Some((100, 1000))),
    );
    assert_eq!(
        out,
        vec![MountProbe {
            path: "/run/media/gm/NTFS".into(),
            mount: Some(id("36", "8:17")),
            outcome: ProbeOutcome::Usage(DriveUsage::from_percent(90)),
        }]
    );
}

#[test]
fn concurrent_callers_coalesce_one_probe_and_both_receive_usage() {
    let inflight = Arc::new(Mutex::new(HashMap::new()));
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let calls = Arc::new(AtomicUsize::new(0));

    let entered_ref = Arc::clone(&entered);
    let release_ref = Arc::clone(&release);
    let calls_ref = Arc::clone(&calls);
    let reader: BlocksReader = Arc::new(move |_| {
        calls_ref.fetch_add(1, Ordering::SeqCst);
        entered_ref.wait();
        release_ref.wait();
        Some((500, 1000))
    });

    let inflight_a = Arc::clone(&inflight);
    let reader_a = Arc::clone(&reader);
    let first = std::thread::spawn(move || {
        read_mounted_usages_with(
            &["/run/media/gm/NTFS".into()],
            SAMPLE_MOUNTINFO,
            Duration::from_millis(500),
            inflight_a,
            reader_a,
        )
    });
    entered.wait();

    let inflight_b = Arc::clone(&inflight);
    let reader_b = Arc::clone(&reader);
    let second = std::thread::spawn(move || {
        read_mounted_usages_with(
            &["/run/media/gm/NTFS".into()],
            SAMPLE_MOUNTINFO,
            Duration::from_millis(500),
            inflight_b,
            reader_b,
        )
    });

    let key = (id("36", "8:17"), PathBuf::from("/run/media/gm/NTFS"));
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if inflight.lock().unwrap().get(&key).map_or(0, Vec::len) == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    release.wait();

    let expected = vec![MountProbe {
        path: "/run/media/gm/NTFS".into(),
        mount: Some(id("36", "8:17")),
        outcome: ProbeOutcome::Usage(DriveUsage::from_percent(50)),
    }];
    assert_eq!(first.join().unwrap(), expected);
    assert_eq!(second.join().unwrap(), expected);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(inflight.lock().unwrap().is_empty());
}

#[test]
fn hung_fuseblk_and_kernel_mounts_time_out_without_blocking_healthy_or_leaking_threads() {
    let inflight = Arc::new(Mutex::new(HashMap::new()));
    let release_fuse = Arc::new(Barrier::new(2));
    let release_kernel = Arc::new(Barrier::new(2));
    let fuse_calls = Arc::new(AtomicUsize::new(0));
    let kernel_calls = Arc::new(AtomicUsize::new(0));

    let release_fuse_ref = Arc::clone(&release_fuse);
    let release_kernel_ref = Arc::clone(&release_kernel);
    let fuse_calls_ref = Arc::clone(&fuse_calls);
    let kernel_calls_ref = Arc::clone(&kernel_calls);
    let reader: BlocksReader = Arc::new(move |path| {
        if path == Path::new("/run/media/gm/NTFS") {
            fuse_calls_ref.fetch_add(1, Ordering::SeqCst);
            release_fuse_ref.wait();
            return Some((500, 1000));
        }
        if path == Path::new("/run/media/gm/USB") {
            kernel_calls_ref.fetch_add(1, Ordering::SeqCst);
            release_kernel_ref.wait();
            return Some((300, 1000));
        }
        Some((360, 1000))
    });

    let paths = vec![
        "/".into(),
        "/run/media/gm/USB".into(),
        "/run/media/gm/NTFS".into(),
    ];
    let start = Instant::now();
    let first = read_mounted_usages_with(
        &paths,
        SAMPLE_MOUNTINFO,
        Duration::from_millis(40),
        Arc::clone(&inflight),
        Arc::clone(&reader),
    );
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(
        outcomes(first.clone()),
        vec![
            (
                "/".into(),
                ProbeOutcome::Usage(DriveUsage::from_percent(64))
            ),
            ("/run/media/gm/USB".into(), ProbeOutcome::Pending),
            ("/run/media/gm/NTFS".into(), ProbeOutcome::Pending),
        ]
    );
    assert_eq!(fuse_calls.load(Ordering::SeqCst), 1);
    assert_eq!(kernel_calls.load(Ordering::SeqCst), 1);

    let ntfs_key = (id("36", "8:17"), PathBuf::from("/run/media/gm/NTFS"));
    let usb_key = (id("35", "8:1"), PathBuf::from("/run/media/gm/USB"));
    {
        let map = inflight.lock().unwrap();
        assert!(map.get(&ntfs_key).unwrap().is_empty());
        assert!(map.get(&usb_key).unwrap().is_empty());
    }

    let second = read_mounted_usages_with(
        &paths,
        SAMPLE_MOUNTINFO,
        Duration::from_millis(40),
        Arc::clone(&inflight),
        Arc::clone(&reader),
    );
    assert_eq!(second, first);
    assert_eq!(fuse_calls.load(Ordering::SeqCst), 1);
    assert_eq!(kernel_calls.load(Ordering::SeqCst), 1);

    release_fuse.wait();
    release_kernel.wait();
}

#[test]
fn drive_usage_defaults_to_false_in_uischema() {
    let defaults = crate::uischema::defaults();
    assert_eq!(
        defaults
            .get("places")
            .and_then(|p| p.get("driveUsage"))
            .and_then(crate::jsondoc::Json::as_bool),
        Some(false)
    );
}
