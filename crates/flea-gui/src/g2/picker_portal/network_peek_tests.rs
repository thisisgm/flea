//! Picker SMB repair peeks run on a dedicated OS thread with bounded permits and drop cleanly on cancel/shutdown.
use super::super::tests::fixture::{fixture, Fixture};
use super::*;
use crate::g2::device_rail::process::{Event as ChildEvent, Handle, Job, Outcome, Runner};
use crate::window::network_peek::{self, test_support};
use gpui::TestAppContext;
use std::cell::RefCell;

#[derive(Default)]
struct QueuedRunner {
    jobs: RefCell<Vec<(Vec<String>, async_channel::Sender<ChildEvent>)>>,
}

impl Runner for QueuedRunner {
    fn start(&self, job: Job) -> Handle {
        let (handle, sender) = Handle::detached();
        self.jobs.borrow_mut().push((job.argv, sender));
        handle
    }
}

impl QueuedRunner {
    fn finish(&self, head: &[&str], code: i32, stdout: &str) {
        let mut jobs = self.jobs.borrow_mut();
        let index = jobs
            .iter()
            .position(|(argv, _)| {
                argv.iter()
                    .map(String::as_str)
                    .take(head.len())
                    .eq(head.iter().copied())
            })
            .unwrap_or_else(|| panic!("no {head:?} job was started"));
        let (_, sender) = jobs.remove(index);
        sender
            .try_send(ChildEvent::Exited(Outcome {
                code,
                stdout: stdout.into(),
                stderr: String::new(),
            }))
            .unwrap();
    }
}

fn open_picker(cx: &mut TestAppContext) -> (Fixture, Rc<QueuedRunner>) {
    cx.scheduler().allow_parking();
    let runner = Rc::new(QueuedRunner::default());
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let cloned = runner.clone();
    f.update(|picker, cx| picker.start_network(cloned, cx));
    f.cx.run_until_parked();
    (f, runner)
}

fn smb_entry(uri: &str) -> RailEntry {
    RailEntry {
        group: Group::Network,
        kind: Kind::Share,
        label: "Share".into(),
        uri: uri.into(),
        mounted: Some(true),
        ..Default::default()
    }
}

#[gpui::test]
fn picker_network_peek_runs_off_shared_background_executor(cx: &mut TestAppContext) {
    let guard = test_support::lock();
    let hook = guard.intercept();
    let (mut f, _runner) = open_picker(cx);
    let target = f.root.0.join("share");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("hello.txt"), "ok").unwrap();
    let main_thread = std::thread::current().id();
    let path = target.to_string_lossy().into_owned();

    f.update(|picker, cx| {
        picker.network_effect(
            &Effect::Peek {
                generation: 1,
                path: path.clone(),
                count: 16,
            },
            cx,
        );
    });

    // Without running GPUI's background executor, a dedicated OS thread must already have read the directory.
    let opened_off_executor = match hook.try_wait_ready(test_support::WATCHDOG) {
        Some(paused) => {
            assert_ne!(paused.thread_id(), main_thread);
            assert_eq!(paused.thread_name(), "flea-net-peek");
            assert_eq!(paused.path(), path);
            assert!(!paused.failed());
            assert_eq!(paused.entries(), ["hello.txt"]);
            assert!(paused.release_and_wait());
            true
        }
        None => false,
    };
    drop(hook);
    f.cx.run_until_parked();
    f.update(|picker, cx| picker.stop_places(cx));
    f.cx.run_until_parked();
    guard.wait_idle();
    assert_eq!(test_support::active_threads(), 0);
    assert!(
        opened_off_executor,
        "Picker::network_peek must run std::fs::read_dir on a dedicated OS thread, not GPUI's shared background executor"
    );
}

#[gpui::test]
fn picker_network_peek_opens_existing_repair_directory(cx: &mut TestAppContext) {
    let _guard = test_support::lock();
    let (mut f, runner) = open_picker(cx);
    let target = f.root.0.join("smb-share:server=nas,share=test");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("alpha.txt"), "ok").unwrap();
    let target_text = target.to_string_lossy().into_owned();

    let entry = smb_entry("smb://dan@nas/test");
    f.update(|picker, cx| picker.open_network(&entry, cx));
    f.cx.run_until_parked();
    runner.finish(&["gio", "info"], 0, &format!("local path: {target_text}\n"));

    f.settle_children(|f| f.read(|picker| picker.listing.location == target_text));
    assert_eq!(
        f.read(|picker| picker.rail.network.as_ref().unwrap().waiting),
        None
    );
    f.update(|picker, cx| picker.stop_places(cx));
    f.cx.run_until_parked();
}

#[gpui::test]
fn picker_network_peek_reports_missing_directory_failure(cx: &mut TestAppContext) {
    let _guard = test_support::lock();
    let (mut f, runner) = open_picker(cx);
    let missing = f.root.0.join("smb-share:server=nas,share=missing");
    let missing_text = missing.to_string_lossy().into_owned();

    let entry = smb_entry("smb://dan@nas/missing");
    f.update(|picker, cx| picker.open_network(&entry, cx));
    f.cx.run_until_parked();
    runner.finish(
        &["gio", "info"],
        0,
        &format!("local path: {missing_text}\n"),
    );

    f.settle_children(|f| {
        f.read(|picker| {
            picker.rail.network.as_ref().unwrap().waiting.is_none()
                && picker.message.as_ref().is_some_and(|m| m.error)
        })
    });
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
    f.update(|picker, cx| picker.stop_places(cx));
    f.cx.run_until_parked();
}

#[gpui::test]
fn picker_network_peek_cancels_in_flight_without_shutdown_and_preserves_newer_request(
    cx: &mut TestAppContext,
) {
    let guard = test_support::lock();
    let hook = guard.intercept();
    let (mut f, runner) = open_picker(cx);
    let target = f.root.0.join("smb-share:server=nas,share=cancelled");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("item.txt"), "ok").unwrap();
    let target_text = target.to_string_lossy().into_owned();

    let first = smb_entry("smb://dan@nas/cancelled");
    f.update(|picker, cx| picker.open_network(&first, cx));
    f.cx.run_until_parked();
    runner.finish(&["gio", "info"], 0, &format!("local path: {target_text}\n"));
    f.cx.run_until_parked();

    let paused = hook.wait_ready();
    assert_eq!(
        f.read(|picker| picker.rail.network.as_ref().unwrap().waiting),
        Some(1)
    );
    assert!(
        !paused.is_receiver_closed(),
        "live Network::peek task must hold the receiver open before cancellation"
    );

    // Cancel without shutting down the service; draining the executor drops the cancelled task and receiver before any reply.
    f.update(|picker, cx| picker.cancel_network(cx));
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.rail.network.as_ref().unwrap().waiting),
        None
    );
    assert!(
        paused.is_receiver_closed(),
        "cancel_network must drop Network::peek and its receiver before the worker reply arrives"
    );

    // Start a newer request before releasing the cancelled worker reply.
    let second = smb_entry("smb://dan@nas/second");
    f.update(|picker, cx| picker.open_network(&second, cx));
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.rail.network.as_ref().unwrap().waiting),
        Some(2)
    );

    // Releasing the cancelled worker reply must fail delivery and leave navigation, status, and newer wait intact.
    assert!(!paused.release_and_wait());
    drop(hook);
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
    assert!(f.read(|picker| picker.message.is_none()));
    assert_eq!(
        f.read(|picker| picker.rail.network.as_ref().unwrap().waiting),
        Some(2)
    );

    f.update(|picker, cx| picker.stop_places(cx));
    f.cx.run_until_parked();
    guard.wait_idle();
    assert_eq!(test_support::active_threads(), 0);
}

#[gpui::test]
fn picker_network_peek_stop_places_cancels_in_flight_peek(cx: &mut TestAppContext) {
    let guard = test_support::lock();
    let hook = guard.intercept();
    let (mut f, runner) = open_picker(cx);
    let target = f.root.0.join("smb-share:server=nas,share=shutdown");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("item.txt"), "ok").unwrap();
    let target_text = target.to_string_lossy().into_owned();

    let entry = smb_entry("smb://dan@nas/shutdown");
    f.update(|picker, cx| picker.open_network(&entry, cx));
    f.cx.run_until_parked();
    runner.finish(&["gio", "info"], 0, &format!("local path: {target_text}\n"));
    f.cx.run_until_parked();

    let paused = hook.wait_ready();
    assert_eq!(
        f.read(|picker| picker.rail.network.as_ref().unwrap().waiting),
        Some(1)
    );
    assert!(!paused.is_receiver_closed());

    // Shutdown via stop_places must cancel and drop the peek receiver before the worker reply is released.
    f.update(|picker, cx| picker.stop_places(cx));
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.rail.network.as_ref().unwrap().waiting),
        None
    );
    assert!(
        paused.is_receiver_closed(),
        "stop_places must drop Network::peek and its receiver before the worker reply arrives"
    );

    assert!(!paused.release_and_wait());
    drop(hook);
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
    assert!(f.read(|picker| picker.message.is_none()));
    guard.wait_idle();
    assert_eq!(test_support::active_threads(), 0);
}

#[gpui::test]
fn picker_network_peek_exhausted_permits_fail_cleanly_and_recover(cx: &mut TestAppContext) {
    let guard = test_support::lock();
    let hook = guard.intercept();
    let (mut f, runner) = open_picker(cx);
    let target = f.root.0.join("smb-share:server=nas,share=bounded");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("alpha.txt"), "ok").unwrap();
    let target_text = target.to_string_lossy().into_owned();

    // Hold all 4 shared peek permits via live workers.
    let mut held_receivers = Vec::new();
    let mut held_workers = Vec::new();
    for _ in 0..4 {
        held_receivers.push(network_peek::read_dir(target_text.clone(), 8));
        held_workers.push(hook.wait_ready());
    }
    assert_eq!(test_support::active_threads(), 4);

    // A 5th peek through Picker must see the closed channel immediately and fail without hanging.
    let entry = smb_entry("smb://dan@nas/bounded");
    f.update(|picker, cx| picker.open_network(&entry, cx));
    f.cx.run_until_parked();
    runner.finish(&["gio", "info"], 0, &format!("local path: {target_text}\n"));
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.rail.network.as_ref().unwrap().waiting),
        None
    );
    assert!(f.read(|picker| picker.message.as_ref().is_some_and(|m| m.error)));
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
    assert_eq!(test_support::active_threads(), 4);

    // Release the 4 held permits and confirm a subsequent picker repair peek succeeds cleanly.
    for worker in held_workers {
        assert!(worker.release_and_wait());
    }
    for rx in held_receivers {
        let (names, failed) = rx.recv_blocking().expect("held permit must deliver");
        assert!(!failed);
        assert_eq!(names, ["alpha.txt"]);
    }
    drop(hook);
    guard.wait_idle();
    assert_eq!(test_support::active_threads(), 0);

    f.update(|picker, cx| picker.open_network(&entry, cx));
    f.cx.run_until_parked();
    runner.finish(&["gio", "info"], 0, &format!("local path: {target_text}\n"));
    f.settle_children(|f| f.read(|picker| picker.listing.location == target_text));
    assert_eq!(
        f.read(|picker| picker.rail.network.as_ref().unwrap().waiting),
        None
    );
    f.update(|picker, cx| picker.stop_places(cx));
    f.cx.run_until_parked();
    guard.wait_idle();
    assert_eq!(test_support::active_threads(), 0);
}
