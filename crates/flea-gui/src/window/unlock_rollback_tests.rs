//! Shared blocking rollback loop and nonblocking interactive async rollback expiry tests.
use super::*;
use crate::g2::device_rail::process::{HeldSpawn, KillProbe};
use std::collections::HashMap;

#[derive(Default)]
struct LockConfig {
    delay: Duration,
    hold_spawn: bool,
    starts: Arc<AtomicUsize>,
    finished: Arc<AtomicBool>,
    started_tx: Option<std::sync::mpsc::Sender<()>>,
    held_spawn: Option<HeldSpawn>,
    probe: Option<KillProbe>,
}

impl LockConfig {
    fn delayed(delay: Duration) -> Self {
        Self {
            delay,
            ..Self::default()
        }
    }

    fn held_spawn(started_tx: std::sync::mpsc::Sender<()>) -> Self {
        Self {
            hold_spawn: true,
            started_tx: Some(started_tx),
            ..Self::default()
        }
    }
}

#[derive(Default)]
struct MultiDevices {
    started: RefCell<Vec<Started>>,
    locks: RefCell<HashMap<String, LockConfig>>,
    workers: RefCell<Vec<std::thread::JoinHandle<()>>>,
}

impl MultiDevices {
    fn set_lock(&self, device: &str, config: LockConfig) {
        self.locks.borrow_mut().insert(device.to_owned(), config);
    }

    fn answer(&self, program: &str, body: &str) {
        self.started
            .borrow()
            .iter()
            .rev()
            .find(|(job, _)| job.argv[0] == program)
            .expect("the request started this child")
            .1
            .try_send(Event::Exited(Outcome {
                stdout: body.into(),
                ..Outcome::default()
            }))
            .unwrap();
    }

    fn lock_status(&self, device: &str) -> (usize, bool) {
        let locks = self.locks.borrow();
        let track = locks.get(device).expect("configured lock device");
        (
            track.starts.load(Ordering::SeqCst),
            track.finished.load(Ordering::SeqCst),
        )
    }

    fn lock_killed(&self, device: &str) -> bool {
        self.locks
            .borrow()
            .get(device)
            .and_then(|track| track.probe.as_ref())
            .is_some_and(KillProbe::killed)
    }

    fn release_held_spawns(&self) {
        for track in self.locks.borrow_mut().values_mut() {
            track.held_spawn.take();
        }
    }

    fn join_workers(&self) {
        for worker in self.workers.borrow_mut().drain(..) {
            let _ = worker.join();
        }
    }
}

impl Drop for MultiDevices {
    fn drop(&mut self) {
        self.release_held_spawns();
        self.join_workers();
    }
}

impl Runner for MultiDevices {
    fn start(&self, job: Job) -> Handle {
        if job.argv.first().map(String::as_str) == Some("udisksctl")
            && job.argv.get(1).map(String::as_str) == Some("lock")
            && let Some(device) = job.argv.get(3).cloned()
            && let Some(track) = self.locks.borrow_mut().get_mut(&device)
        {
            track.starts.fetch_add(1, Ordering::SeqCst);
            if track.hold_spawn {
                let (handle, events, held, probe) = Handle::with_held_spawn();
                track.held_spawn = Some(held);
                track.probe = Some(probe);
                if let Some(tx) = track.started_tx.take() {
                    let _ = tx.send(());
                }
                self.started.borrow_mut().push((job, events));
                return handle;
            }
            let (handle, events, probe) = Handle::probed();
            let _ = events.try_send(Event::Started);
            let delay = track.delay;
            let done = track.finished.clone();
            let tx = events.clone();
            let worker = std::thread::spawn(move || {
                let start = Instant::now();
                while start.elapsed() < delay && !probe.killed() {
                    let left = delay.saturating_sub(start.elapsed());
                    std::thread::sleep(left.min(Duration::from_millis(10)));
                }
                if probe.killed() {
                    let _ = tx.try_send(Event::Exited(Outcome::code(-1)));
                    return;
                }
                done.store(true, Ordering::SeqCst);
                let _ = tx.try_send(Event::Exited(Outcome {
                    stdout: "Locked.\n".into(),
                    ..Outcome::default()
                }));
            });
            self.workers.borrow_mut().push(worker);
            self.started.borrow_mut().push((job, events));
            return handle;
        }
        let (handle, events) = Handle::detached();
        let _ = events.try_send(Event::Started);
        self.started.borrow_mut().push((job, events));
        handle
    }
}

fn open_with_devices(
    devices: Rc<dyn Runner>,
    device: Option<&str>,
    cx: &mut TestAppContext,
) -> (Entity<Shell>, VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(crate::state::constructor_fixture::Services {
            backend: |_, cx| {
                let (backend, requests) = crate::backend::Backend::test_channel();
                cx.on_release(move |_, _| drop(requests)).detach();
                Ok(backend)
            },
            monitor: Some(|| Err(std::io::Error::other("no monitor"))),
        });
        cx.set_global(crate::g2::device_rail::source::fixture::Services {
            runner: devices.clone(),
            hostname: "fixture".into(),
            watch_wakes: None,
        });
    });
    let settings = flea::jsondoc::parse(r#"{"view":"list","places":{"rail":"hidden"}}"#).unwrap();
    let mut launch = Launch::resolve(
        Settings::from_json(settings),
        Arguments::default(),
        "/fixture/home",
    );
    launch.unlock = device.map(str::to_owned);
    let locale = crate::window::locale::Snapshot {
        revision: 1,
        catalog: Arc::new(crate::test_catalogs::english()),
    };
    let (_send, events) = async_channel::unbounded();
    let (shell, mut vcx) =
        cx.add_window_view(|window, cx| Shell::new(launch, locale, events, window, cx));
    frame(&mut vcx);
    (shell, vcx)
}

type UnmountWindow = (
    Entity<Shell>,
    VisualTestContext,
    async_channel::Sender<Event>,
);

fn begin_unmount_for(
    devices: &Rc<MultiDevices>,
    name: &str,
    device: &str,
    dm: &str,
    cx: &mut TestAppContext,
) -> UnmountWindow {
    let (shell, mut vcx) = open_with_devices(devices.clone(), Some(device), cx);
    let lsblk = format!(
        r#"{{"blockdevices":[{{"name":"{name}","path":"{device}","type":"part","label":"{name}","fstype":"crypto_LUKS","fsver":"2","size":2000000}}]}}"#
    );
    devices.answer("lsblk", &lsblk);
    frame(&mut vcx);
    vcx.simulate_keystrokes("s e c r e t enter");
    frame(&mut vcx);
    devices.answer("udisksctl", &format!("Unlocked {device} as {dm}.\n"));
    frame(&mut vcx);
    assert_eq!(
        devices.started.borrow().last().unwrap().0.argv,
        ["udisksctl", "mount", "--block-device", dm]
    );
    vcx.simulate_keystrokes("escape");
    frame(&mut vcx);
    devices
        .started
        .borrow()
        .last()
        .unwrap()
        .1
        .try_send(Event::Exited(Outcome::code(-1)))
        .unwrap();
    frame(&mut vcx);
    assert_eq!(
        devices.started.borrow().last().unwrap().0.argv,
        ["udisksctl", "unmount", "--block-device", dm]
    );
    let unmount_tx = devices.started.borrow().last().unwrap().1.clone();
    (shell, vcx, unmount_tx)
}

fn backend_out(
    shell: &Entity<Shell>,
    vcx: &VisualTestContext,
) -> async_channel::Sender<crate::backend::Event> {
    shell.read_with(vcx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .backend
            .as_ref()
            .unwrap()
            .test_output()
    })
}

fn delayed_unmount(
    unmount_tx: async_channel::Sender<Event>,
    dm: &'static str,
    delay: Duration,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        let _ = unmount_tx.try_send(Event::Exited(Outcome {
            stdout: format!("Unmounted {dm}.\n"),
            ..Outcome::default()
        }));
    })
}

fn sleep_until(deadline: Instant) {
    if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
        std::thread::sleep(wait);
    }
}

fn spawn_pair_unmounts(
    unmount_a: async_channel::Sender<Event>,
    unmount_b: async_channel::Sender<Event>,
) -> [std::thread::JoinHandle<()>; 2] {
    [
        delayed_unmount(unmount_a, "/dev/dm-0", Duration::from_millis(4500)),
        delayed_unmount(unmount_b, "/dev/dm-1", Duration::from_millis(500)),
    ]
}

fn setup_pair(cx: &mut TestAppContext) -> (Rc<MultiDevices>, UnmountWindow, UnmountWindow) {
    let devices = Rc::new(MultiDevices::default());
    devices.set_lock("/dev/sdb1", LockConfig::delayed(Duration::from_millis(100)));
    devices.set_lock("/dev/sdc1", LockConfig::delayed(Duration::from_secs(1)));
    let a = begin_unmount_for(&devices, "sdb1", "/dev/sdb1", "/dev/dm-0", cx);
    let b = begin_unmount_for(&devices, "sdc1", "/dev/sdc1", "/dev/dm-1", cx);
    (devices, a, b)
}

#[gpui::test]
fn l8_concurrent_rollbacks_share_blocking_loop_without_starvation(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    cx.update(|cx| cx.set_quit_mode(gpui::QuitMode::LastWindowClosed));
    let (devices, (shell_a, mut vcx_a, unmount_a), (shell_b, mut vcx_b, unmount_b)) =
        setup_pair(cx);
    let (out_a, out_b) = (backend_out(&shell_a, &vcx_a), backend_out(&shell_b, &vcx_b));

    // Close both windows interactively: A (4.5 s unmount + 0.1 s lock) is registered before B (0.5 s + 1.0 s).
    assert!(!vcx_a.update(|window, cx| shell_a.update(cx, |shell, cx| shell.close(window, cx))));
    assert!(!vcx_b.update(|window, cx| shell_b.update(cx, |shell, cx| shell.close(window, cx))));
    let workers = spawn_pair_unmounts(unmount_a, unmount_b);

    out_a.try_send(crate::backend::Event::Drained).unwrap();
    out_b.try_send(crate::backend::Event::Drained).unwrap();
    drop((shell_a, shell_b, vcx_a, vcx_b));
    cx.run_until_parked();

    workers.into_iter().for_each(|worker| {
        let _ = worker.join();
    });
    devices.join_workers();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    assert_eq!(devices.lock_status("/dev/sdb1"), (1, true));
    assert_eq!(devices.lock_status("/dev/sdc1"), (1, true));
}

#[gpui::test]
fn l8_direct_quit_drain_shares_loop_with_registered_rollbacks(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let (devices, (shell_a, mut vcx_a, unmount_a), (shell_b, mut vcx_b, unmount_b)) =
        setup_pair(cx);

    // Close window B interactively so drain B is registered while window A stays open for direct quit.
    assert!(!vcx_b.update(|window, cx| shell_b.update(cx, |shell, cx| shell.close(window, cx))));
    let workers = spawn_pair_unmounts(unmount_a, unmount_b);

    // Direct quit on window A must drain direct A and registered B together in one shared loop.
    vcx_a.update(|_, cx| shell_a.update(cx, |shell, cx| shell.quit(cx)));

    workers.into_iter().for_each(|worker| {
        let _ = worker.join();
    });
    devices.join_workers();
    assert_eq!(devices.lock_status("/dev/sdb1"), (1, true));
    assert_eq!(devices.lock_status("/dev/sdc1"), (1, true));
}

#[gpui::test]
fn l8_interactive_async_rollback_expiry_does_not_block_ui_thread(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let devices = Rc::new(MultiDevices::default());
    let (lock_started_tx, lock_started_rx) = std::sync::mpsc::channel();
    devices.set_lock("/dev/sdb1", LockConfig::held_spawn(lock_started_tx));

    let (shell_1, mut vcx_1, unmount_1) =
        begin_unmount_for(&devices, "sdb1", "/dev/sdb1", "/dev/dm-0", cx);
    let (_shell_2, _vcx_2) = open_with_devices(devices.clone(), None, cx);
    let out_1 = backend_out(&shell_1, &vcx_1);

    // Close window 1 interactively while window 2 remains open.
    let closed_at = Instant::now();
    assert!(!vcx_1.update(|window, cx| shell_1.update(cx, |shell, cx| shell.close(window, cx))));
    out_1.try_send(crate::backend::Event::Drained).unwrap();
    drop((shell_1, vcx_1));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);

    // Finish unmount right before the 5 s async deadline so lock starts with its spawn guard held across expiry.
    sleep_until(closed_at + Duration::from_millis(4750));
    unmount_1
        .try_send(Event::Exited(Outcome {
            stdout: "Unmounted /dev/dm-0.\n".into(),
            ..Outcome::default()
        }))
        .unwrap();
    cx.run_until_parked();
    assert!(lock_started_rx.try_recv().is_ok());
    assert!(!devices.lock_killed("/dev/sdb1"));

    // Advance past the 5 s async deadline so drive_async wakes and drops RollbackDrain on the UI thread.
    sleep_until(closed_at + Duration::from_millis(5050));
    let sentinel_ran = Rc::new(std::cell::Cell::new(false));
    let sentinel_slot = sentinel_ran.clone();
    cx.spawn(async move |_| {
        sentinel_slot.set(true);
    })
    .detach();

    let (release_locks, lock_holder) = devices
        .locks
        .borrow()
        .get("/dev/sdb1")
        .and_then(|track| track.held_spawn.as_ref())
        .expect("held spawn present")
        .hold_locks_on_thread();
    cx.run_until_parked();
    let killed = devices.lock_killed("/dev/sdb1");
    let _ = release_locks.send(());
    let completed_while_locked = lock_holder.join().unwrap();
    devices.release_held_spawns();

    assert!(
        completed_while_locked,
        "interactive async expiry blocked on held spawn or child lock"
    );
    assert!(sentinel_ran.get(), "foreground sentinel task must run");
    assert!(killed, "interactive async expiry must cancel lock handle");
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

#[path = "unlock_rollback_r4_tests.rs"]
mod r4_tests;
