//! Event-driven device watch: zero idle wakes, uevent/inotify coalescing, eventfd shutdown, and fallback.
use super::devices::POLL_MS as DEV_POLL_MS;
use super::listing::{POLL_MS as LIST_POLL_MS, SAFETY_POLL_MS};
use super::process::{Event as ChildEvent, Handle, Job, Outcome, Runner};
use super::source::Source;
use super::watch::{parse_uevent, DeviceWatch, InotifyWatch, WakeKind, WatchEvent, SETTLE};
use flea::jsondoc::Json;
use gpui::{AppContext, TestAppContext};
use std::{
    cell::RefCell,
    os::{
        fd::OwnedFd,
        unix::net::{UnixDatagram, UnixStream},
    },
    path::PathBuf,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(super) struct TempDir(pub(super) PathBuf);

impl TempDir {
    pub(super) fn new(tag: &str) -> Self {
        let base = std::env::temp_dir().join(format!(
            "flea-watch-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let output = std::process::Command::new("mktemp")
            .arg("-d")
            .arg(base.with_extension("XXXXXXXX"))
            .output()
            .unwrap();
        assert!(output.status.success());
        let path = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
        assert!(path.is_absolute() && path.starts_with(std::env::temp_dir()));
        std::fs::write(path.join(".flea-test-sandbox"), "device watch\n").unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        assert!(self.0.is_absolute() && self.0.join(".flea-test-sandbox").is_file());
        std::fs::remove_dir_all(&self.0).unwrap();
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

fn receive(events: &async_channel::Receiver<WatchEvent>, wait: Duration) -> Option<WatchEvent> {
    futures_lite::future::block_on(futures_lite::future::or(
        async { events.recv().await.ok() },
        async {
            async_io::Timer::after(wait).await;
            None
        },
    ))
}

fn libudev_event(properties: &[u8]) -> Vec<u8> {
    const HEADER: u32 = 40;
    let mut frame = b"libudev\0".to_vec();
    frame.extend(0xfeedcafe_u32.to_be_bytes());
    frame.extend(HEADER.to_ne_bytes());
    frame.extend(HEADER.to_ne_bytes());
    frame.extend((properties.len() as u32).to_ne_bytes());
    frame.extend([0; 16]);
    frame.extend(properties);
    frame
}

#[test]
fn uevent_parser_filters_libudev_frames() {
    for (action, subsystem, expected) in [
        ("add", "block", WakeKind::ALL),
        ("change", "scsi", WakeKind::ALL),
        ("remove", "mmc", WakeKind::ALL),
        ("add", "usb", WakeKind::ALL),
        ("add", "usb_device", WakeKind::ALL),
        ("bind", "usb", WakeKind::NONE),
        ("unbind", "block", WakeKind::NONE),
        ("change", "power_supply", WakeKind::NONE),
    ] {
        let properties = format!("ACTION={action}\0SUBSYSTEM={subsystem}\0DEVNAME=sdb1\0");
        assert_eq!(
            parse_uevent(&libudev_event(properties.as_bytes())),
            expected
        );
    }
}

#[test]
fn uevent_parser_ignores_raw_and_truncated_frames() {
    let frame = libudev_event(b"ACTION=add\0SUBSYSTEM=block\0");
    for end in 0..frame.len() {
        assert_eq!(parse_uevent(&frame[..end]), WakeKind::NONE);
    }
    let raw = b"add@/devices/pci0/block/sdb/sdb1\0ACTION=add\0SUBSYSTEM=block\0";
    assert_eq!(parse_uevent(raw), WakeKind::NONE);
}

#[test]
fn controlled_watch_idles_and_drop_wakes_the_thread() {
    let (_writer, reader) = UnixDatagram::pair().unwrap();
    reader.set_nonblocking(true).unwrap();
    let (_mount_writer, mount_reader) = UnixDatagram::pair().unwrap();
    let (watch, wakes) =
        DeviceWatch::start_with(Some(mount_reader.into()), Some(reader.into()), None, SETTLE);
    assert_eq!(receive(&wakes, SETTLE * 2), Some(WatchEvent::Armed));
    let exited = watch.exit_flag();
    assert_eq!(receive(&wakes, SETTLE * 2), None);
    assert!(!exited.load(Ordering::Acquire));
    drop(watch);
    assert!(wait_for_exit(&exited, Duration::from_secs(2)));
}

#[test]
fn losing_a_required_descriptor_closes_the_wake_channel() {
    let (writer, reader) = UnixStream::pair().unwrap();
    reader.set_nonblocking(true).unwrap();
    let (_mount_writer, mount_reader) = UnixDatagram::pair().unwrap();
    let (watch, wakes) =
        DeviceWatch::start_with(Some(mount_reader.into()), Some(reader.into()), None, SETTLE);
    assert_eq!(receive(&wakes, SETTLE * 2), Some(WatchEvent::Armed));
    drop(writer);
    assert!(wait_for_exit(&watch.exit_flag(), Duration::from_secs(2)));
    assert!(wakes.is_closed());
}

#[test]
fn kernel_watch_starts_and_stops_when_supported() {
    let (watch, _wakes) = DeviceWatch::start();
    let exited = watch.exit_flag();
    drop(watch);
    assert!(wait_for_exit(&exited, Duration::from_secs(2)));
}

#[test]
fn uevent_burst_coalesces_into_one_wake_and_ignores_unrelated_subsystems() {
    let (writer, reader) = UnixDatagram::pair().unwrap();
    reader.set_nonblocking(true).unwrap();
    let reader_fd = OwnedFd::from(reader);
    let (_mount_writer, mount_reader) = UnixDatagram::pair().unwrap();
    let (watch, wakes) = DeviceWatch::start_with(
        Some(mount_reader.into()),
        Some(reader_fd),
        None,
        Duration::from_millis(60),
    );
    let exited = watch.exit_flag();
    assert_eq!(receive(&wakes, SETTLE * 2), Some(WatchEvent::Armed));

    for noise in [
        b"ACTION=change\0SUBSYSTEM=power_supply\0".as_slice(),
        b"ACTION=change\0SUBSYSTEM=thermal\0".as_slice(),
        b"ACTION=bind\0SUBSYSTEM=usb\0".as_slice(),
    ] {
        writer.send(&libudev_event(noise)).unwrap();
    }
    std::thread::sleep(Duration::from_millis(140));
    assert!(
        wakes.try_recv().is_err(),
        "unrelated uevents must not wake the device rail"
    );

    let sent_at = Instant::now();
    for event in [
        b"ACTION=add\0SUBSYSTEM=usb\0".as_slice(),
        b"ACTION=add\0SUBSYSTEM=scsi\0".as_slice(),
        b"ACTION=add\0SUBSYSTEM=block\0DEVNAME=sdb\0".as_slice(),
        b"ACTION=add\0SUBSYSTEM=block\0DEVNAME=sdb1\0".as_slice(),
    ] {
        writer.send(&libudev_event(event)).unwrap();
    }
    let wake = receive(&wakes, Duration::from_secs(2));
    assert_eq!(wake, Some(WatchEvent::Wake(WakeKind::ALL)));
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
    let inotify_fd = InotifyWatch::open(vec![dir.0.clone()]).expect("inotify watch opens");
    let (_mount_writer, mount_reader) = UnixDatagram::pair().unwrap();
    let (_uevent_writer, uevent_reader) = UnixDatagram::pair().unwrap();
    uevent_reader.set_nonblocking(true).unwrap();
    let (watch, wakes) = DeviceWatch::start_with(
        Some(mount_reader.into()),
        Some(uevent_reader.into()),
        Some(inotify_fd),
        Duration::from_millis(50),
    );
    let exited = watch.exit_flag();
    assert_eq!(receive(&wakes, SETTLE * 2), Some(WatchEvent::Armed));

    for i in 0..5 {
        std::fs::write(dir.0.join(format!("mount-{i}")), b"ok").unwrap();
    }
    let wake = receive(&wakes, Duration::from_secs(2));
    assert_eq!(wake, Some(WatchEvent::Wake(WakeKind::MOUNTS)));

    std::thread::sleep(Duration::from_millis(120));
    assert!(
        wakes.try_recv().is_err(),
        "a burst of directory writes must coalesce into one mounts wake"
    );

    drop(watch);
    assert!(wait_for_exit(&exited, Duration::from_millis(500)));
}

#[test]
fn late_runtime_dir_and_deleted_watch_are_rearmed() {
    let root = TempDir::new("late");
    let parent = root.0.join("config");
    let dir = parent.join("gtk-3.0");
    let inotify = InotifyWatch::open(vec![dir.clone()]).unwrap();
    let (_mount_writer, mount_reader) = UnixDatagram::pair().unwrap();
    let (_uevent_writer, uevent_reader) = UnixDatagram::pair().unwrap();
    uevent_reader.set_nonblocking(true).unwrap();
    let (_watch, wakes) = DeviceWatch::start_with(
        Some(mount_reader.into()),
        Some(uevent_reader.into()),
        Some(inotify),
        SETTLE,
    );
    assert_eq!(receive(&wakes, SETTLE * 2), Some(WatchEvent::Armed));
    let wait = || {
        assert_eq!(
            receive(&wakes, Duration::from_secs(2)),
            Some(WatchEvent::Wake(WakeKind::MOUNTS))
        )
    };

    std::fs::create_dir_all(&dir).unwrap();
    wait();
    std::fs::write(dir.join("bookmarks"), b"first").unwrap();
    wait();
    std::fs::remove_file(dir.join("bookmarks")).unwrap();
    std::fs::remove_dir(&dir).unwrap();
    wait();

    std::fs::create_dir(&dir).unwrap();
    wait();
    std::fs::write(dir.join("bookmarks"), b"second").unwrap();
    wait();

    let moved = root.0.join("old-gtk");
    std::fs::rename(&dir, moved).unwrap();
    wait();
    std::fs::create_dir(&dir).unwrap();
    wait();
    std::fs::write(dir.join("bookmarks"), b"third").unwrap();
    wait();
}

#[test]
fn unavailable_kernel_fds_close_without_arming() {
    let (_mount_writer, mount_reader) = UnixDatagram::pair().unwrap();
    let (_uevent_writer, uevent_reader) = UnixDatagram::pair().unwrap();
    for (watch, wakes) in [
        DeviceWatch::start_with(None, Some(uevent_reader.into()), None, SETTLE),
        DeviceWatch::start_with(Some(mount_reader.into()), None, None, SETTLE),
    ] {
        assert!(wait_for_exit(&watch.exit_flag(), Duration::from_secs(2)));
        assert_eq!(wakes.try_recv(), Err(async_channel::TryRecvError::Closed));
    }
}

#[derive(Default)]
pub(super) struct CountingRunner {
    pub(super) started: RefCell<Vec<String>>,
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
fn event_driven_source_safely_polls_gio_and_refreshes_through_watch_channel(
    cx: &mut TestAppContext,
) {
    let runner = Rc::new(CountingRunner::default());
    let (send, wakes) = async_channel::unbounded();
    let source = cx.new(|_| {
        Source::new(runner.clone(), Some("testhost".into()), &Json::Null).with_watch_wakes(wakes)
    });
    source.update(cx, |source, cx| source.set_polling(true, cx));
    cx.run_until_parked();
    runner.started.borrow_mut().clear();
    send.try_send(WatchEvent::Armed).unwrap();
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

    cx.executor()
        .advance_clock(Duration::from_millis(SAFETY_POLL_MS - 1));
    cx.run_until_parked();
    assert_eq!((count("lsblk"), count("gio")), (1, 1));

    for minute in 1..=3 {
        let elapsed = if minute == 1 { 1 } else { SAFETY_POLL_MS };
        cx.executor().advance_clock(Duration::from_millis(elapsed));
        cx.run_until_parked();
        assert_eq!((count("lsblk"), count("gio")), (1, minute + 1));
    }

    send.try_send(WatchEvent::Wake(WakeKind::MOUNTS)).unwrap();
    cx.run_until_parked();
    assert_eq!((count("lsblk"), count("gio")), (1, 5));

    send.try_send(WatchEvent::Wake(WakeKind::DEVICES)).unwrap();
    cx.run_until_parked();
    assert_eq!((count("lsblk"), count("gio")), (2, 5));

    let advance = |ms| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };
    advance(1);
    send.try_send(WatchEvent::Wake(WakeKind::DEVICES)).unwrap();
    advance(0);
    assert_eq!((count("lsblk"), count("gio")), (3, 5));
    advance(LIST_POLL_MS - 2);
    assert_eq!((count("lsblk"), count("gio")), (3, 5));
    advance(1);
    assert_eq!((count("lsblk"), count("gio")), (3, 6));
    advance(SAFETY_POLL_MS - 1);
    assert_eq!((count("lsblk"), count("gio")), (3, 6));
    advance(1);
    assert_eq!((count("lsblk"), count("gio")), (3, 7));

    send.try_send(WatchEvent::Wake(WakeKind::ALL)).unwrap();
    cx.run_until_parked();
    assert_eq!((count("lsblk"), count("gio")), (4, 8));

    // A closed watch channel restores both five-second fallback polls.
    drop(send);
    cx.run_until_parked();
    cx.executor()
        .advance_clock(Duration::from_millis(DEV_POLL_MS));
    cx.run_until_parked();
    assert_eq!((count("lsblk"), count("gio")), (5, 9));
}
