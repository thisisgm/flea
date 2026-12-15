use super::{
    devices,
    listing::POLL_MS,
    process::{Event, Handle, Job, Outcome, Runner},
    source::Source,
    watch::{DeviceWatch, InotifyWatch, WatchEvent, SETTLE},
};
use flea::jsondoc::Json;
use gpui::{AppContext, TestAppContext};
use std::{
    cell::RefCell,
    fs,
    os::unix::net::UnixDatagram,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

#[derive(Default)]
struct CountingRunner {
    lsblk: RefCell<usize>,
    gio: RefCell<usize>,
}

impl CountingRunner {
    fn lsblk(&self) -> usize {
        *self.lsblk.borrow()
    }

    fn gio(&self) -> usize {
        *self.gio.borrow()
    }
}

impl Runner for CountingRunner {
    fn start(&self, job: Job) -> Handle {
        let (handle, send) = Handle::detached();
        let stdout = match job.argv[0].as_str() {
            "lsblk" => {
                *self.lsblk.borrow_mut() += 1;
                r#"{"blockdevices":[]}"#.to_owned()
            }
            "gio" => {
                *self.gio.borrow_mut() += 1;
                String::new()
            }
            _ => String::new(),
        };
        send.try_send(Event::Exited(Outcome {
            stdout,
            ..Outcome::default()
        }))
        .unwrap();
        handle
    }
}

#[gpui::test]
fn kernel_watch_without_inotify_parks_devices_but_keeps_listing_fallback_poll(
    cx: &mut TestAppContext,
) {
    let (_writer, uevent) = UnixDatagram::pair().unwrap();
    uevent.set_nonblocking(true).unwrap();
    let (_mount_writer, mountinfo) = UnixDatagram::pair().unwrap();
    let (_watch, wakes) =
        DeviceWatch::start_with(Some(mountinfo.into()), Some(uevent.into()), None, SETTLE);

    let first = wakes
        .recv_blocking()
        .expect("watch reports kernel-only coverage when inotify is absent");
    assert_eq!(first, WatchEvent::KernelOnly);

    let runner = Rc::new(CountingRunner::default());
    let (send, manual) = async_channel::unbounded();
    let source = cx.new(|_| {
        Source::new(runner.clone(), Some("testhost".into()), &Json::Null).with_watch_wakes(manual)
    });
    source.update(cx, |source, cx| source.set_polling(true, cx));
    cx.run_until_parked();
    send.try_send(first).unwrap();
    cx.run_until_parked();
    let lsblk_armed = runner.lsblk();
    let gio_armed = runner.gio();

    cx.executor()
        .advance_clock(Duration::from_millis(devices::POLL_MS * 3));
    cx.run_until_parked();
    assert_eq!(
        runner.lsblk(),
        lsblk_armed,
        "devices stay parked with working kernel watches"
    );

    cx.executor()
        .advance_clock(Duration::from_millis(POLL_MS + 100));
    cx.run_until_parked();
    assert!(
        runner.gio() > gio_armed,
        "saved shares keep fallback polling when inotify is unavailable"
    );
}

#[gpui::test]
fn losing_directory_watch_mid_run_resumes_listing_fallback_poll(cx: &mut TestAppContext) {
    let runner = Rc::new(CountingRunner::default());
    let (send, wakes) = async_channel::unbounded();
    let source = cx.new(|_| {
        Source::new(runner.clone(), Some("testhost".into()), &Json::Null).with_watch_wakes(wakes)
    });
    source.update(cx, |source, cx| source.set_polling(true, cx));
    cx.run_until_parked();
    send.try_send(WatchEvent::Armed).unwrap();
    cx.run_until_parked();
    let gio_armed = runner.gio();

    cx.executor()
        .advance_clock(Duration::from_millis(POLL_MS * 2));
    cx.run_until_parked();
    assert_eq!(
        runner.gio(),
        gio_armed,
        "full coverage keeps listing parked while idle"
    );

    send.try_send(WatchEvent::KernelOnly).unwrap();
    cx.run_until_parked();
    let gio_after_kernel_only = runner.gio();
    cx.executor()
        .advance_clock(Duration::from_millis(POLL_MS + 100));
    cx.run_until_parked();
    assert!(
        runner.gio() > gio_after_kernel_only,
        "losing inotify resumes the saved-share fallback poll"
    );
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("flea-watch-cov-{tag}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn recv_until(
    wakes: &async_channel::Receiver<WatchEvent>,
    want: WatchEvent,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match wakes.try_recv() {
            Ok(event) if event == want => return true,
            Ok(_) => {}
            Err(async_channel::TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(5)),
            Err(async_channel::TryRecvError::Closed) => return false,
        }
    }
    false
}

#[test]
fn inotify_rearm_tracks_target_and_empty_completeness() {
    let empty = InotifyWatch::open(Vec::new()).expect("open empty inotify");
    assert!(
        !empty.is_complete(),
        "empty watch dir list must fail safe to kernel-only"
    );

    let root = TempDir::new("rearm");
    let target = root.path().join("gvfs");
    let mut watch = InotifyWatch::open(vec![target.clone()]).expect("open inotify");
    assert!(
        watch.is_complete(),
        "absent target under an armed parent stays complete"
    );

    fs::write(&target, b"not-a-directory").unwrap();
    watch.rearm();
    assert!(
        !watch.is_complete(),
        "existing non-directory target that fails IN_ONLYDIR must mark incomplete"
    );

    fs::remove_file(&target).unwrap();
    fs::create_dir(&target).unwrap();
    watch.rearm();
    assert!(
        watch.is_complete(),
        "recreating the directory restores full watch completeness"
    );
}

#[test]
fn run_watch_emits_kernel_only_when_real_inotify_loses_coverage() {
    let root = TempDir::new("midrun");
    let target = root.path().join("gvfs");
    fs::create_dir(&target).unwrap();
    let inotify = InotifyWatch::open(vec![target.clone()]).expect("open inotify");
    assert!(inotify.is_complete());

    let (_writer, uevent) = UnixDatagram::pair().unwrap();
    uevent.set_nonblocking(true).unwrap();
    let (_mount_writer, mountinfo) = UnixDatagram::pair().unwrap();
    let (_watch, wakes) = DeviceWatch::start_with(
        Some(mountinfo.into()),
        Some(uevent.into()),
        Some(inotify),
        Duration::from_millis(20),
    );
    assert_eq!(wakes.recv_blocking().unwrap(), WatchEvent::Armed);

    fs::remove_dir(&target).unwrap();
    fs::write(&target, b"blocked").unwrap();
    assert!(
        recv_until(&wakes, WatchEvent::KernelOnly, Duration::from_secs(2)),
        "run_watch must emit KernelOnly after real inotify rearm loses target coverage"
    );
}

#[test]
fn run_watch_retries_coverage_when_channel_is_full_without_parking() {
    let root = TempDir::new("fullchan");
    let target = root.path().join("gvfs");
    fs::create_dir(&target).unwrap();
    let inotify = InotifyWatch::open(vec![target.clone()]).expect("open inotify");

    let (_uevent_writer, uevent) = UnixDatagram::pair().unwrap();
    uevent.set_nonblocking(true).unwrap();
    let (_mount_writer, mountinfo) = UnixDatagram::pair().unwrap();
    let (watch, wakes) = DeviceWatch::start_with_capacity(
        Some(mountinfo.into()),
        Some(uevent.into()),
        Some(inotify),
        Duration::from_millis(40),
        1,
    );
    let armed_wait = Instant::now() + Duration::from_secs(2);
    while wakes.is_empty() && Instant::now() < armed_wait {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(wakes.len(), 1, "initial Armed fills the 1-slot channel");

    fs::remove_dir(&target).unwrap();
    fs::write(&target, b"blocked").unwrap();
    std::thread::sleep(Duration::from_millis(180));

    let retries = watch.coverage_full_retries();
    assert!(
        (1..=12).contains(&retries),
        "full-channel coverage retry must pace by settle instead of spinning: retries={retries}"
    );
    assert_eq!(wakes.recv_blocking().unwrap(), WatchEvent::Armed);
    assert!(
        recv_until(&wakes, WatchEvent::KernelOnly, Duration::from_secs(2)),
        "coverage retry must deliver KernelOnly once a full channel drains"
    );
}
