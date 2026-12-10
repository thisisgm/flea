//! Event-driven device watch: zero idle wakes, uevent/inotify coalescing, eventfd shutdown, and fallback.
use super::devices::{Devices, POLL_MS as DEV_POLL_MS};
use super::listing::{Listing, POLL_MS as LIST_POLL_MS};
use super::process::{Event as ChildEvent, Handle, Job, Outcome, Runner};
use super::source::Source;
use super::watch::{open_inotify, parse_uevent, DeviceWatch, WakeKind, SETTLE};
use flea::jsondoc::Json;
use gpui::{AppContext, TestAppContext};
use std::{
    cell::RefCell,
    os::{fd::OwnedFd, unix::net::UnixDatagram},
    path::PathBuf,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let base = std::env::temp_dir().join(format!(
            "flea-watch-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&base).unwrap();
        Self(base)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait_for_exit(flag: &AtomicBool, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if flag.load(Ordering::Acquire) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    flag.load(Ordering::Acquire)
}

#[test]
fn uevent_parser_filters_subsystems_and_bind_noise() {
    assert_eq!(
        parse_uevent(b"add@/devices/pci0/block/sdb1\0ACTION=add\0SUBSYSTEM=block\0"),
        WakeKind::ALL
    );
    assert_eq!(
        parse_uevent(b"add@/devices/pci0/usb1\0ACTION=add\0SUBSYSTEM=usb\0"),
        WakeKind::ALL
    );
    assert_eq!(
        parse_uevent(b"remove@/devices/pci0/mmc0\0ACTION=remove\0SUBSYSTEM=mmc\0"),
        WakeKind::ALL
    );
    assert_eq!(
        parse_uevent(b"bind@/devices/pci0/usb1\0ACTION=bind\0SUBSYSTEM=usb\0"),
        WakeKind::NONE
    );
    assert_eq!(
        parse_uevent(b"change@/devices/power_supply/BAT0\0ACTION=change\0SUBSYSTEM=power_supply\0"),
        WakeKind::NONE
    );
    assert_eq!(
        parse_uevent(b"change@/devices/thermal/zone0\0ACTION=change\0SUBSYSTEM=thermal\0"),
        WakeKind::NONE
    );
}

#[test]
fn kernel_watch_idles_with_zero_wakes_and_drop_exits_promptly() {
    let (watch, wakes) = DeviceWatch::start();
    assert!(
        watch.armed(),
        "Linux /proc/self/mountinfo and NETLINK_KOBJECT_UEVENT should arm cleanly"
    );
    let exited = watch.exit_flag();
    assert!(!exited.load(Ordering::Acquire));

    // Settle for 1.6 s at idle: zero periodic wakes may fire.
    let idle_deadline = Instant::now() + Duration::from_millis(1_600);
    let mut wake_count = 0usize;
    while Instant::now() < idle_deadline {
        if wakes.try_recv().is_ok() {
            wake_count += 1;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(wake_count, 0, "idle kernel watch must emit zero wakes");

    let drop_start = Instant::now();
    drop(watch);
    assert!(
        drop_start.elapsed() < Duration::from_millis(100),
        "Drop must not block the UI thread"
    );
    assert!(
        wait_for_exit(&exited, Duration::from_millis(500)),
        "eventfd stop must wake and exit the poll(2) thread promptly"
    );
}

#[test]
fn uevent_burst_coalesces_into_one_wake_and_ignores_unrelated_subsystems() {
    let (writer, reader) = UnixDatagram::pair().unwrap();
    reader.set_nonblocking(true).unwrap();
    let reader_fd = OwnedFd::from(reader);
    let (watch, wakes) =
        DeviceWatch::start_with(None, Some(reader_fd), None, true, Duration::from_millis(60));
    let exited = watch.exit_flag();

    for noise in [
        b"change@/power\0ACTION=change\0SUBSYSTEM=power_supply\0".as_slice(),
        b"change@/thermal\0ACTION=change\0SUBSYSTEM=thermal\0".as_slice(),
        b"bind@/usb\0ACTION=bind\0SUBSYSTEM=usb\0".as_slice(),
    ] {
        writer.send(noise).unwrap();
    }
    std::thread::sleep(Duration::from_millis(140));
    assert!(
        wakes.try_recv().is_err(),
        "unrelated uevents must not wake the device rail"
    );

    let sent_at = Instant::now();
    for event in [
        b"add@/usb1\0ACTION=add\0SUBSYSTEM=usb\0".as_slice(),
        b"add@/scsi0\0ACTION=add\0SUBSYSTEM=scsi\0".as_slice(),
        b"add@/block/sdb\0ACTION=add\0SUBSYSTEM=block\0".as_slice(),
        b"add@/block/sdb1\0ACTION=add\0SUBSYSTEM=block\0".as_slice(),
    ] {
        writer.send(event).unwrap();
    }
    let wake = futures_lite::future::block_on(futures_lite::future::or(
        async { wakes.recv().await.ok() },
        async {
            async_io::Timer::after(Duration::from_millis(600)).await;
            None
        },
    ));
    assert_eq!(wake, Some(WakeKind::ALL));
    assert!(sent_at.elapsed() < Duration::from_millis(500));

    std::thread::sleep(Duration::from_millis(120));
    assert!(
        wakes.try_recv().is_err(),
        "a burst of uevents must coalesce into a single wake"
    );

    drop(watch);
    assert!(wait_for_exit(&exited, Duration::from_millis(500)));
}

#[test]
fn inotify_runtime_dir_change_coalesces_into_one_mounts_wake() {
    let dir = TempDir::new("gvfs");
    let inotify_fd = open_inotify(std::slice::from_ref(&dir.0)).expect("inotify watch opens");
    let (watch, wakes) = DeviceWatch::start_with(
        None,
        None,
        Some(inotify_fd),
        true,
        Duration::from_millis(50),
    );
    let exited = watch.exit_flag();

    for i in 0..5 {
        std::fs::write(dir.0.join(format!("mount-{i}")), b"ok").unwrap();
    }
    let wake = futures_lite::future::block_on(futures_lite::future::or(
        async { wakes.recv().await.ok() },
        async {
            async_io::Timer::after(Duration::from_millis(600)).await;
            None
        },
    ));
    assert_eq!(wake, Some(WakeKind::MOUNTS));

    std::thread::sleep(Duration::from_millis(120));
    assert!(
        wakes.try_recv().is_err(),
        "a burst of directory writes must coalesce into one mounts wake"
    );

    drop(watch);
    assert!(wait_for_exit(&exited, Duration::from_millis(500)));
}

#[test]
fn unavailable_kernel_fds_report_unarmed_and_fallback_polls_periodically() {
    let (watch, _wakes) = DeviceWatch::start_with(None, None, None, false, SETTLE);
    assert!(!watch.armed());
    assert!(wait_for_exit(
        &watch.exit_flag(),
        Duration::from_millis(200)
    ));

    // Fallback mode (event_driven = false) retains periodic 5 s polling.
    let mut fallback_dev = Devices::new("host");
    assert!(!fallback_dev.tick(0).is_empty());
    fallback_dev.list_exited(&Outcome {
        code: 0,
        stdout: r#"{"blockdevices":[]}"#.into(),
        stderr: String::new(),
    });
    assert_eq!(fallback_dev.deadline(), Some(DEV_POLL_MS));

    let mut fallback_list = Listing::new();
    assert!(!fallback_list.tick(0).is_empty());
    fallback_list.exited(&Outcome::default(), 10);
    assert_eq!(fallback_list.due(10), Some(LIST_POLL_MS));

    // Event-driven mode (event_driven = true) arms no idle timer after the first answer.
    let mut driven_dev = Devices::new("host");
    driven_dev.event_driven = true;
    assert!(!driven_dev.tick(0).is_empty());
    driven_dev.list_exited(&Outcome {
        code: 0,
        stdout: r#"{"blockdevices":[]}"#.into(),
        stderr: String::new(),
    });
    assert_eq!(driven_dev.deadline(), None);
    assert!(driven_dev.tick(DEV_POLL_MS * 10).is_empty());

    let mut driven_list = Listing::new();
    driven_list.event_driven = true;
    assert!(!driven_list.tick(0).is_empty());
    driven_list.exited(&Outcome::default(), 10);
    assert_eq!(driven_list.due(10), None);
    assert!(driven_list.tick(LIST_POLL_MS * 10).is_empty());
}

#[derive(Default)]
struct CountingRunner {
    started: RefCell<Vec<String>>,
}

impl Runner for CountingRunner {
    fn start(&self, job: Job) -> Handle {
        let program = job.argv.first().cloned().unwrap_or_default();
        self.started.borrow_mut().push(program.clone());
        let (handle, sender) = Handle::detached();
        let stdout = if program == "lsblk" {
            r#"{"blockdevices":[]}"#.into()
        } else {
            String::new()
        };
        let _ = sender.try_send(ChildEvent::Exited(Outcome {
            code: 0,
            stdout,
            stderr: String::new(),
        }));
        handle
    }
}

#[gpui::test]
fn event_driven_source_spawns_zero_idle_subprocesses_and_refreshes_on_wake(
    cx: &mut TestAppContext,
) {
    let runner = Rc::new(CountingRunner::default());
    let source = cx.new(|_| {
        Source::new(runner.clone(), Some("testhost".into()), &Json::Null).with_kernel_watch()
    });
    source.update(cx, |source, cx| source.set_polling(true, cx));
    cx.run_until_parked();

    let count = |prog: &str| {
        runner
            .started
            .borrow()
            .iter()
            .filter(|p| p.as_str() == prog)
            .count()
    };
    assert_eq!(count("lsblk"), 1, "initial lsblk runs once");
    assert_eq!(count("gio"), 1, "initial gio mount -li runs once");

    // Advance 60 seconds of simulated time + 1.5 s real idle wall time: zero additional spawns.
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(1_500));
    cx.run_until_parked();
    assert_eq!(count("lsblk"), 1, "idle must spawn 0 additional lsblk");
    assert_eq!(count("gio"), 1, "idle must spawn 0 additional gio");

    // A mounts-only wake refreshes only gio; an ALL wake refreshes both once.
    source.update(cx, |source, cx| source.on_watch_wake(WakeKind::MOUNTS, cx));
    cx.run_until_parked();
    assert_eq!(count("lsblk"), 1);
    assert_eq!(count("gio"), 2);

    source.update(cx, |source, cx| source.on_watch_wake(WakeKind::ALL, cx));
    cx.run_until_parked();
    assert_eq!(count("lsblk"), 2);
    assert_eq!(count("gio"), 3);

    // Stopping polling tears down the kernel watch without blocking.
    let stop_at = Instant::now();
    source.update(cx, |source, cx| source.set_polling(false, cx));
    assert!(stop_at.elapsed() < Duration::from_millis(100));
}
