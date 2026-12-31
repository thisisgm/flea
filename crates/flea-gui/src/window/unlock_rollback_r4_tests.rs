//! Round 4 rollback regression tests: stuck writer interleaving and cooperative expired-spawn retries.
use super::*;
use crate::navigation::folder_state;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};

struct ChildGuard(Option<std::process::Child>);

impl ChildGuard {
    fn spawn_sleep() -> Self {
        let mut command = Command::new("sleep");
        command.arg("30").stdin(Stdio::null()).process_group(0);
        Self(Some(command.spawn().expect("sleep starts")))
    }

    fn id(&self) -> u32 {
        self.0.as_ref().expect("live sleep child").id()
    }

    fn wait_exit_signal(&mut self, limit: Duration) -> Option<i32> {
        let child = self.0.as_mut()?;
        let started = Instant::now();
        while started.elapsed() < limit {
            if let Some(status) = child.try_wait().expect("try_wait") {
                self.0 = None;
                return status.signal();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn close_and_drain(shell: Entity<Shell>, mut vcx: VisualTestContext, cx: &mut TestAppContext) {
    let out = backend_out(&shell, &vcx);
    assert!(!vcx.update(|window, cx| shell.update(cx, |shell, cx| shell.close(window, cx))));
    out.try_send(crate::backend::Event::Drained).unwrap();
    drop((shell, vcx));
    cx.run_until_parked();
}

fn unmount_at(
    unmount_tx: async_channel::Sender<Event>,
    dm: &'static str,
    at: Instant,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        sleep_until(at);
        let _ = unmount_tx.try_send(Event::Exited(Outcome {
            stdout: format!("Unmounted {dm}.\n"),
            ..Outcome::default()
        }));
    })
}

#[gpui::test]
fn l8_stuck_writer_on_quit_services_registered_rollback_within_both_deadlines(
    cx: &mut TestAppContext,
) {
    cx.scheduler().allow_parking();
    let devices = Rc::new(MultiDevices::default());
    devices.set_lock("/dev/sdc1", LockConfig::delayed(Duration::from_secs(1)));

    let (shell_b, vcx_b, unmount_b) =
        begin_unmount_for(&devices, "sdc1", "/dev/sdc1", "/dev/dm-1", cx);
    let (shell_a, mut vcx_a) = open_with_devices(devices.clone(), None, cx);

    let t0 = Instant::now();
    close_and_drain(shell_b, vcx_b, cx);
    let unmount_worker = unmount_at(unmount_b, "/dev/dm-1", t0 + Duration::from_millis(3600));

    sleep_until(t0 + Duration::from_millis(3400));
    vcx_a.update(|_, cx| {
        shell_a.update(cx, |shell, _| {
            *shell.panes[0].as_ref().unwrap().nav.writer.borrow_mut() =
                folder_state::Writer::stuck();
        });
    });

    let quit_started = Instant::now();
    vcx_a.update(|_, cx| shell_a.update(cx, |shell, cx| shell.quit(cx)));
    let quit_elapsed = quit_started.elapsed();

    let _ = unmount_worker.join();
    devices.join_workers();
    assert!(
        quit_elapsed >= folder_state::CLOSE_WRITES
            && quit_elapsed < folder_state::CLOSE_WRITES + Duration::from_secs(1),
        "quit writer wait must obey CLOSE_WRITES bound: {quit_elapsed:?}"
    );
    assert_eq!(
        devices.lock_status("/dev/sdc1"),
        (1, true),
        "registered rollback B must finish cleanly while quit waits on stuck folder writer"
    );
}

#[gpui::test]
fn l8_stuck_writer_on_interactive_close_services_registered_rollback(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let devices = Rc::new(MultiDevices::default());
    devices.set_lock("/dev/sdc1", LockConfig::delayed(Duration::from_secs(1)));

    let (shell_b, vcx_b, unmount_b) =
        begin_unmount_for(&devices, "sdc1", "/dev/sdc1", "/dev/dm-1", cx);
    let (shell_a, mut vcx_a) = open_with_devices(devices.clone(), None, cx);
    let (_shell_c, _vcx_c) = open_with_devices(devices.clone(), None, cx);

    let t0 = Instant::now();
    close_and_drain(shell_b, vcx_b, cx);
    let unmount_worker = unmount_at(unmount_b, "/dev/dm-1", t0 + Duration::from_millis(3600));

    sleep_until(t0 + Duration::from_millis(3400));
    vcx_a.update(|_, cx| {
        shell_a.update(cx, |shell, _| {
            *shell.panes[0].as_ref().unwrap().nav.writer.borrow_mut() =
                folder_state::Writer::stuck();
        });
    });

    let out_a = backend_out(&shell_a, &vcx_a);
    let close_started = Instant::now();
    assert!(!vcx_a.update(|window, cx| shell_a.update(cx, |shell, cx| shell.close(window, cx))));
    let close_elapsed = close_started.elapsed();
    out_a.try_send(crate::backend::Event::Drained).unwrap();
    drop((shell_a, vcx_a));
    cx.run_until_parked();

    let _ = unmount_worker.join();
    devices.join_workers();
    assert!(
        close_elapsed >= folder_state::CLOSE_WRITES
            && close_elapsed < folder_state::CLOSE_WRITES + Duration::from_secs(1),
        "interactive close writer wait must obey CLOSE_WRITES bound: {close_elapsed:?}"
    );
    assert_eq!(
        devices.lock_status("/dev/sdc1"),
        (1, true),
        "registered rollback B must finish cleanly while interactive close waits on stuck writer"
    );
    assert_eq!(
        cx.update(|cx| cx.windows().len()),
        1,
        "unrelated open window C must remain open"
    );
}

#[gpui::test]
fn l8_expired_held_spawn_retries_cooperatively_without_starving_live_rollback(
    cx: &mut TestAppContext,
) {
    cx.scheduler().allow_parking();
    let mut a2_child = ChildGuard::spawn_sleep();
    let a2_pid = a2_child.id();

    let devices = Rc::new(MultiDevices::default());
    let (a1_started_tx, a1_started_rx) = std::sync::mpsc::channel();
    let (a2_started_tx, a2_started_rx) = std::sync::mpsc::channel();
    devices.set_lock("/dev/sdb1", LockConfig::held_spawn(a1_started_tx));
    devices.set_lock("/dev/sdd1", LockConfig::held_spawn(a2_started_tx));
    devices.set_lock("/dev/sdc1", LockConfig::delayed(Duration::from_millis(65)));

    let (shell_a1, vcx_a1, unmount_a1) =
        begin_unmount_for(&devices, "sdb1", "/dev/sdb1", "/dev/dm-0", cx);
    let (shell_a2, vcx_a2, unmount_a2) =
        begin_unmount_for(&devices, "sdd1", "/dev/sdd1", "/dev/dm-2", cx);
    let (shell_b, vcx_b, unmount_b) =
        begin_unmount_for(&devices, "sdc1", "/dev/sdc1", "/dev/dm-1", cx);
    let (shell_d, mut vcx_d) = open_with_devices(devices.clone(), None, cx);

    let t_a = Instant::now();
    close_and_drain(shell_a1, vcx_a1, cx);
    close_and_drain(shell_a2, vcx_a2, cx);
    sleep_until(t_a + Duration::from_millis(100));
    close_and_drain(shell_b, vcx_b, cx);

    // Start A1 and A2 locks right before their 5 s deadline with both spawns held across expiry.
    sleep_until(t_a + Duration::from_millis(4850));
    unmount_a1
        .try_send(Event::Exited(Outcome {
            stdout: "Unmounted /dev/dm-0.\n".into(),
            ..Outcome::default()
        }))
        .unwrap();
    unmount_a2
        .try_send(Event::Exited(Outcome {
            stdout: "Unmounted /dev/dm-2.\n".into(),
            ..Outcome::default()
        }))
        .unwrap();
    cx.run_until_parked();
    assert!(a1_started_rx.recv_timeout(Duration::from_secs(1)).is_ok());
    assert!(a2_started_rx.recv_timeout(Duration::from_secs(1)).is_ok());

    let a2_held = devices
        .locks
        .borrow_mut()
        .get_mut("/dev/sdd1")
        .and_then(|track| track.held_spawn.take())
        .expect("A2 held spawn present");
    let a2_publisher = std::thread::spawn(move || {
        sleep_until(t_a + Duration::from_millis(5025));
        a2_held.finish_with_pid(a2_pid);
    });
    let b_unmount = unmount_at(unmount_b, "/dev/dm-1", t_a + Duration::from_millis(5005));

    sleep_until(t_a + Duration::from_millis(4940));
    vcx_d.update(|_, cx| shell_d.update(cx, |shell, cx| shell.quit(cx)));

    devices.release_held_spawns();
    let _ = a2_publisher.join();
    let _ = b_unmount.join();
    devices.join_workers();

    let a2_signal = a2_child.wait_exit_signal(Duration::from_millis(500));
    assert_eq!(
        devices.lock_status("/dev/sdc1"),
        (1, true),
        "live drain B must finish cleanly without losing budget to expired held-spawn retries"
    );
    assert_eq!(
        a2_signal,
        Some(9),
        "expired held-spawn A2 must still kill its child once released within its 50 ms retry window"
    );
}

#[derive(Default)]
struct HeldProbeRunner {
    held: RefCell<Vec<HeldSpawn>>,
    events: RefCell<Vec<async_channel::Sender<Event>>>,
    probes: RefCell<Vec<KillProbe>>,
}

impl HeldProbeRunner {
    fn take_held(&self) -> HeldSpawn {
        self.held.borrow_mut().remove(0)
    }

    fn release_held(&self) {
        self.held.borrow_mut().clear();
    }

    fn all_killed(&self) -> bool {
        let probes = self.probes.borrow();
        !probes.is_empty() && probes.iter().all(KillProbe::killed)
    }
}

impl Drop for HeldProbeRunner {
    fn drop(&mut self) {
        self.release_held();
    }
}

impl Runner for HeldProbeRunner {
    fn start(&self, job: Job) -> Handle {
        if job.argv.first().map(String::as_str) == Some("lsblk") {
            let (handle, events, held, probe) = Handle::with_held_spawn();
            self.held.borrow_mut().push(held);
            self.events.borrow_mut().push(events);
            self.probes.borrow_mut().push(probe);
            return handle;
        }
        let (handle, events) = Handle::detached();
        let _ = events.try_send(Event::Started);
        handle
    }
}

#[gpui::test]
fn l8_held_rail_probe_on_quit_retries_cooperatively_without_starving_rollback(
    cx: &mut TestAppContext,
) {
    cx.scheduler().allow_parking();
    let devices = Rc::new(MultiDevices::default());
    devices.set_lock("/dev/sdc1", LockConfig::delayed(Duration::from_millis(65)));
    let probes = Rc::new(HeldProbeRunner::default());

    let (shell_b, vcx_b, unmount_b) =
        begin_unmount_for(&devices, "sdc1", "/dev/sdc1", "/dev/dm-1", cx);
    let (shell_a, mut vcx_a) = open_with_devices(probes.clone(), None, cx);

    let t0 = Instant::now();
    close_and_drain(shell_b, vcx_b, cx);
    vcx_a.update(|_, cx| {
        shell_a.update(cx, |shell, cx| {
            shell
                .rail
                .as_ref()
                .expect("rail mounted")
                .devices
                .update(cx, |source, cx| source.poll_now(cx));
        });
    });
    assert_eq!(probes.held.borrow().len(), 1);

    let b_unmount = unmount_at(unmount_b, "/dev/dm-1", t0 + Duration::from_millis(4905));
    sleep_until(t0 + Duration::from_millis(4900));
    vcx_a.update(|_, cx| shell_a.update(cx, |shell, cx| shell.quit(cx)));

    probes.release_held();
    let _ = b_unmount.join();
    devices.join_workers();

    assert!(
        probes.all_killed(),
        "held lsblk rail probe must be signalled during quit"
    );
    assert_eq!(
        devices.lock_status("/dev/sdc1"),
        (1, true),
        "held lsblk rail probe must retry cooperatively without starving registered rollback B"
    );
}

#[gpui::test]
fn l8_late_rail_probe_pid_on_quit_is_killed_within_cooperative_retry_window(
    cx: &mut TestAppContext,
) {
    cx.scheduler().allow_parking();
    let mut probe_child = ChildGuard::spawn_sleep();
    let probe_pid = probe_child.id();
    let probes = Rc::new(HeldProbeRunner::default());
    let (shell_a, mut vcx_a) = open_with_devices(probes.clone(), None, cx);

    vcx_a.update(|_, cx| {
        shell_a.update(cx, |shell, cx| {
            shell
                .rail
                .as_ref()
                .expect("rail mounted")
                .devices
                .update(cx, |source, cx| source.poll_now(cx));
        });
    });
    let held = probes.take_held();
    let publish_at = Instant::now() + Duration::from_millis(25);
    let publisher = std::thread::spawn(move || {
        sleep_until(publish_at);
        held.finish_with_pid(probe_pid);
    });

    let quit_started = Instant::now();
    vcx_a.update(|_, cx| shell_a.update(cx, |shell, cx| shell.quit(cx)));
    let quit_elapsed = quit_started.elapsed();
    let _ = publisher.join();

    let signal = probe_child.wait_exit_signal(Duration::from_millis(500));
    assert!(probes.all_killed(), "lsblk probe kill flag must be set");
    assert_eq!(
        signal,
        Some(9),
        "late-published lsblk PID at +25 ms must be killed within the 50 ms cooperative retry window"
    );
    assert!(
        quit_elapsed < Duration::from_millis(200),
        "quit with single late rail probe must stay bounded: {quit_elapsed:?}"
    );
}
