//! The CLI request through the production constructor, card, input and mount handoff.
use super::*;
use crate::g2::device_rail::process::{Event, Handle, Job, Outcome, Runner};
use crate::window::startup::{Arguments, Launch, Settings};
use gpui::{TestAppContext, VisualTestContext};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use std::{cell::RefCell, rc::Rc, sync::Arc};

type Started = (Job, async_channel::Sender<Event>);

#[derive(Default)]
struct Devices {
    started: RefCell<Vec<Started>>,
    auto_lock: std::cell::Cell<bool>,
    lock_starts: Arc<AtomicUsize>,
    lock_finished: Arc<AtomicBool>,
}

impl Runner for Devices {
    fn start(&self, job: Job) -> Handle {
        let (handle, events) = Handle::detached();
        events.try_send(Event::Started).unwrap();
        if self.auto_lock.get() && job.argv.get(1).map(String::as_str) == Some("lock") {
            self.lock_starts.fetch_add(1, Ordering::SeqCst);
            let done = self.lock_finished.clone();
            let tx = events.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                done.store(true, Ordering::SeqCst);
                let _ = tx.try_send(Event::Exited(Outcome {
                    code: 0,
                    stdout: "Locked.\n".into(),
                    stderr: String::new(),
                }));
            });
        }
        self.started.borrow_mut().push((job, events));
        handle
    }
}

impl Devices {
    fn answer(&self, program: &str, body: &str) {
        self.started
            .borrow()
            .iter()
            .rev()
            .find(|(job, _)| job.argv[0] == program)
            .expect("the request started this child")
            .1
            .try_send(Event::Exited(Outcome {
                code: 0,
                stdout: body.into(),
                stderr: String::new(),
            }))
            .unwrap();
    }
}

fn open(
    settings: &str,
    device: Option<&str>,
    cx: &mut TestAppContext,
) -> (Entity<Shell>, Rc<Devices>, VisualTestContext) {
    let devices = Rc::new(Devices::default());
    cx.update(|cx| {
        cx.set_global(crate::state::constructor_fixture::Services {
            backend: |_, cx| {
                let (backend, requests) = crate::backend::Backend::test_channel();
                cx.on_release(move |_, _| drop(requests)).detach();
                Ok(backend)
            },
            monitor: Some(|| Err(std::io::Error::other("no external monitor in this fixture"))),
        });
        cx.set_global(crate::g2::device_rail::source::fixture::Services {
            runner: devices.clone(),
            hostname: "fixture".into(),
            watch_wakes: None,
        });
    });
    let mut launch = Launch::resolve(
        Settings::from_json(flea::jsondoc::parse(settings).unwrap()),
        Arguments::default(),
        "/fixture/home",
    );
    launch.unlock = device.map(str::to_owned);
    let locale = crate::window::locale::Snapshot {
        revision: 1,
        catalog: Arc::new(crate::test_catalogs::english()),
    };
    let (_send, events) = async_channel::unbounded();
    let (shell, mut cx) =
        cx.add_window_view(|window, cx| Shell::new(launch, locale, events, window, cx));
    frame(&mut cx);
    (shell, devices, cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    cx.run_until_parked();
}

fn view(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<UnlockView> {
    shell.read_with(cx, |shell, _| {
        shell
            .unlock_view()
            .expect("the startup request opened the card")
    })
}

fn begin_post_cancel_unmount(
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    Rc<Devices>,
    VisualTestContext,
    async_channel::Sender<Event>,
) {
    let (shell, devices, mut vcx) = open(
        r#"{"view":"list","places":{"rail":"hidden"}}"#,
        Some("/dev/sdb1"),
        cx,
    );
    devices.answer(
        "lsblk",
        r#"{"blockdevices":[{"name":"sdb1","path":"/dev/sdb1","type":"part","label":"Backup","fstype":"crypto_LUKS","fsver":"2","size":2000000}]}"#,
    );
    frame(&mut vcx);
    vcx.simulate_keystrokes("s e c r e t enter");
    frame(&mut vcx);
    devices.answer("udisksctl", "Unlocked /dev/sdb1 as /dev/dm-0.\n");
    frame(&mut vcx);
    assert_eq!(
        devices.started.borrow().last().unwrap().0.argv,
        ["udisksctl", "mount", "--block-device", "/dev/dm-0"]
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
        ["udisksctl", "unmount", "--block-device", "/dev/dm-0"]
    );
    devices.auto_lock.set(true);
    let unmount_tx = devices.started.borrow().last().unwrap().1.clone();
    (shell, devices, vcx, unmount_tx)
}

fn delayed_unmount_exit(unmount_tx: async_channel::Sender<Event>) -> std::thread::JoinHandle<()> {
    // 500 ms strictly exceeds GPUI's 200 ms SHUTDOWN_TIMEOUT while staying well inside the 5 s rollback budget.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        let _ = unmount_tx.try_send(Event::Exited(Outcome {
            code: 0,
            stdout: "Unmounted /dev/dm-0.\n".into(),
            stderr: String::new(),
        }));
    })
}

#[gpui::test]
fn unlock_launch_opens_once_over_the_focused_dual_pane_and_escape_restores_focus(
    cx: &mut TestAppContext,
) {
    let (shell, devices, mut cx) = open(
        r#"{"view":"dual","dual":{"focus":1,"paths":["/fixture/left","/fixture/right"]}}"#,
        Some("/dev/sdb1"),
        cx,
    );
    let card = view(&shell, &mut cx);
    shell.read_with(&cx, |shell, cx| {
        assert!(
            shell.launch.unlock.is_none(),
            "the request is consumed once"
        );
        assert_eq!(
            shell.rail.as_ref().unwrap().unlock.as_ref().unwrap().side,
            1
        );
        assert!(shell.unlock_layer(cx).is_some());
        assert!(shell.card_holds_keyboard(cx));
        let view = card.read(cx);
        let state = view.host.card.as_ref().unwrap();
        assert_eq!(
            (state.device.as_str(), state.label.as_str()),
            ("/dev/sdb1", "sdb1")
        );
        assert!(state.field.is_empty());
        assert!(!state.unlock_available());
    });
    cx.update(|window, cx| assert!(card.read(cx).focus_handle().is_focused(window)));
    cx.simulate_keystrokes("escape");
    frame(&mut cx);
    shell.read_with(&cx, |shell, cx| assert!(!shell.card_holds_keyboard(cx)));
    cx.update(|window, cx| assert!(shell.read(cx).focus.is_focused(window)));
    assert!(devices
        .started
        .borrow()
        .iter()
        .all(|(job, _)| job.argv[0] != "udisksctl"));
    frame(&mut cx);
    shell.read_with(&cx, |shell, cx| assert!(shell.unlock_layer(cx).is_none()));
}

#[gpui::test]
fn unlock_launch_hidden_rail_names_the_device_and_mounts_with_stdin_only(cx: &mut TestAppContext) {
    let (shell, devices, mut cx) = open(
        r#"{"view":"list","places":{"rail":"hidden"}}"#,
        Some("/dev/sdb1"),
        cx,
    );
    assert_eq!(
        devices.started.borrow().len(),
        1,
        "only the CLI card's one-shot lsblk runs"
    );
    devices.answer("lsblk", r#"{"blockdevices":[{"name":"sdb1","path":"/dev/sdb1","type":"part","label":"Backup","fstype":"crypto_LUKS","fsver":"2","size":2000000}]}"#);
    frame(&mut cx);
    let card = view(&shell, &mut cx);
    card.read_with(&cx, |view, _| {
        let state = view.host.card.as_ref().unwrap();
        assert_eq!(
            (state.label.as_str(), state.crypto.as_str()),
            ("Backup", "LUKS2")
        );
    });
    cx.simulate_keystrokes("s e c r e t enter");
    frame(&mut cx);
    {
        let jobs = devices.started.borrow();
        let job = &jobs.last().unwrap().0;
        assert_eq!(
            job.argv,
            [
                "udisksctl",
                "unlock",
                "--block-device",
                "/dev/sdb1",
                "--key-file",
                "/dev/stdin"
            ]
        );
        assert_eq!(job.stdin.as_ref().unwrap().expose(), b"secret");
        assert_eq!(job.env, [("LC_ALL".into(), "C".into())]);
    }
    devices.answer("udisksctl", "Unlocked /dev/sdb1 as /dev/dm-0.\n");
    frame(&mut cx);
    assert_eq!(
        devices.started.borrow().last().unwrap().0.argv,
        ["udisksctl", "mount", "--block-device", "/dev/dm-0"]
    );
    devices.answer("udisksctl", "Mounted /dev/dm-0 at /run/media/gm/Backup.\n");
    frame(&mut cx);
    shell.read_with(&cx, |shell, cx| {
        assert!(!shell.card_holds_keyboard(cx));
        assert_eq!(
            shell.panes[0].as_ref().unwrap().pane.place(),
            "/run/media/gm/Backup"
        );
    });
}

#[gpui::test]
fn unlock_launch_without_a_request_keeps_the_card_lazy(cx: &mut TestAppContext) {
    let (shell, devices, cx) = open(r#"{"places":{"rail":"hidden"}}"#, None, cx);
    shell.read_with(&cx, |shell, cx| {
        assert!(shell.unlock_view().is_none());
        assert!(shell.unlock_layer(cx).is_none());
    });
    assert!(devices.started.borrow().is_empty());
}

#[gpui::test]
fn atomicity_unlock_escape_returns_keyboard_focus_to_open_trash(cx: &mut TestAppContext) {
    let (shell, _, mut cx) = open(r#"{"view":"list"}"#, None, cx);
    let trash = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell.trash_action("openTrash", window, cx));
            assert!(shell.trash_opened(cx));
            let trash = shell.overlay_return_focus(cx);
            assert_ne!(trash, shell.focus);
            shell.open_unlock(0, "/dev/sdb1", "Test", 1, "crypto_LUKS", window, cx);
            trash
        })
    });
    frame(&mut cx);
    shell.read_with(&cx, |shell, cx| assert!(shell.unlock_holds_keyboard(cx)));
    cx.simulate_keystrokes("escape");
    frame(&mut cx);
    cx.update(|window, cx| {
        assert!(!shell.read(cx).unlock_holds_keyboard(cx));
        assert!(shell.read(cx).trash_opened(cx));
        assert!(trash.is_focused(window));
    });
}

#[gpui::test]
fn l8_quit_during_post_cancel_unmount_completes_luks_lock_rollback(cx: &mut TestAppContext) {
    let (shell, devices, vcx, unmount_tx) = begin_post_cancel_unmount(cx);
    let worker = delayed_unmount_exit(unmount_tx);

    drop(shell);
    drop(vcx);
    cx.shutdown();

    let lock_starts = devices.lock_starts.load(Ordering::SeqCst);
    let lock_finished = devices.lock_finished.load(Ordering::SeqCst);
    let last_argv = devices.started.borrow().last().unwrap().0.argv.clone();
    let _ = worker.join();
    assert_eq!(lock_starts, 1, "udisksctl lock must run exactly once");
    assert!(
        lock_finished,
        "udisksctl lock must finish before direct App::shutdown exits"
    );
    assert_eq!(
        last_argv,
        ["udisksctl", "lock", "--block-device", "/dev/sdb1"]
    );
}

#[gpui::test]
fn l8_sole_window_close_completes_luks_lock_rollback_past_quit_timeout(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_quit_mode(gpui::QuitMode::LastWindowClosed));
    let (shell, devices, mut vcx, unmount_tx) = begin_post_cancel_unmount(cx);
    let backend_out = shell.read_with(&vcx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .backend
            .as_ref()
            .unwrap()
            .test_output()
    });
    let worker = delayed_unmount_exit(unmount_tx);

    // Close the sole window interactively (must not block the UI thread while unmount runs).
    let close_started = Instant::now();
    let closed_now = vcx.update(|window, cx| shell.update(cx, |shell, cx| shell.close(window, cx)));
    let close_elapsed = close_started.elapsed();
    assert!(!closed_now, "window waits for backend drain before removal");
    assert!(
        close_elapsed < Duration::from_millis(100),
        "interactive Shell::close must not block on 500 ms unmount: {close_elapsed:?}"
    );

    // Pane backend drains first (well before the 500 ms unmount finishes), triggering LastWindowClosed quit.
    backend_out
        .try_send(crate::backend::Event::Drained)
        .unwrap();
    drop(shell);
    drop(vcx);
    cx.run_until_parked();

    let lock_starts = devices.lock_starts.load(Ordering::SeqCst);
    let lock_finished = devices.lock_finished.load(Ordering::SeqCst);
    let last_argv = devices.started.borrow().last().unwrap().0.argv.clone();
    let _ = worker.join();
    assert!(
        cx.update(|cx| cx.windows().is_empty()),
        "sole window must have closed via LastWindowClosed"
    );
    assert_eq!(lock_starts, 1, "udisksctl lock must run exactly once");
    assert!(
        lock_finished,
        "sole-window close with early backend EOF must finish udisksctl lock before app exit"
    );
    assert_eq!(
        last_argv,
        ["udisksctl", "lock", "--block-device", "/dev/sdb1"]
    );
}

#[path = "unlock_rollback_tests.rs"]
mod rollback_tests;
