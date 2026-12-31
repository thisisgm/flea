//! SMB repair peek runs on a dedicated OS thread with bounded permits rather than GPUI's shared background executor.
use super::*;
use crate::backend::Backend;
use crate::g2::device_rail::process::{Event, Handle, Job, Outcome, Runner};
use crate::state::tests::shell_with;
use crate::window::network_peek::{self, test_support};
use crate::window::rail::mount_with_source;
use gpui::{AnyView, TestAppContext};
use std::path::PathBuf;
use std::rc::Rc;

struct IdleRunner;

impl Runner for IdleRunner {
    fn start(&self, _job: Job) -> Handle {
        let (handle, send) = Handle::detached();
        let _ = send.try_send(Event::Exited(Outcome::default()));
        handle
    }
}

fn scratch_dir(tag: &str) -> PathBuf {
    let output = std::process::Command::new("mktemp")
        .args(["-d", &format!("/tmp/flea-l8-peek-{tag}.XXXXXXXX")])
        .output()
        .unwrap();
    assert!(output.status.success());
    let root = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
    root
}

#[gpui::test]
fn l8_network_peek_runs_off_shared_background_executor(cx: &mut TestAppContext) {
    let guard = test_support::lock();
    let hook = guard.intercept();
    cx.scheduler().allow_parking();
    let root = scratch_dir("off-bg");
    let target = root.join("share");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("hello.txt"), "ok").unwrap();

    let (backend, _lines) = Backend::test_lines();
    let runner: Rc<dyn Runner> = Rc::new(IdleRunner);
    let (shell, mut cx) = cx.add_window_view(|window, cx| {
        let mut shell = shell_with(backend, cx);
        let mut join = mount_with_source(
            shell.locale.catalog.clone(),
            &shell.launch.settings.data,
            0,
            runner.clone(),
            Some("testhost".into()),
            None,
            cx,
        );
        join.network_runner = runner;
        shell.slots.rail = Some(AnyView::from(join.host.clone()));
        shell.rail = Some(join);
        shell.ensure_network(window, cx);
        shell
    });
    cx.run_until_parked();

    let main_thread = std::thread::current().id();
    let path = target.to_string_lossy().into_owned();
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.network_service(
            &Effect::Peek {
                generation: 1,
                path: path.clone(),
                count: 16,
            },
            window,
            cx,
        );
    });

    // Without running GPUI's background executor, a dedicated OS thread must already have read the directory.
    let paused = hook.try_wait_ready(test_support::WATCHDOG);
    let opened_off_executor = match paused {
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
    cx.run_until_parked();
    shell.update(&mut cx, |shell, cx| shell.quit(cx));
    guard.wait_idle();
    assert_eq!(test_support::active_threads(), 0);
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        opened_off_executor,
        "network_peek must run std::fs::read_dir on a dedicated OS thread, not GPUI's shared background executor"
    );
}

#[test]
fn network_peek_permit_bound_rejects_fifth_and_reuses_after_release() {
    let guard = test_support::lock();
    let hook = guard.intercept();
    let root = scratch_dir("permits");
    let target = root.join("share");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("ok.txt"), "ok").unwrap();
    let path = target.to_string_lossy().into_owned();

    let mut receivers = Vec::new();
    let mut paused = Vec::new();
    for _ in 0..4 {
        receivers.push(network_peek::read_dir(path.clone(), 8));
        paused.push(hook.wait_ready());
    }
    assert_eq!(test_support::active_threads(), 4);

    // The 5th concurrent peek must immediately receive a closed channel without blocking or leaking a permit.
    let fifth = network_peek::read_dir(path.clone(), 8);
    assert!(fifth.is_closed());
    assert!(fifth.try_recv().is_err());
    assert_eq!(test_support::active_threads(), 4);

    for worker in paused {
        assert!(!worker.is_receiver_closed());
        assert!(worker.release_and_wait());
    }
    for receiver in receivers {
        let (names, failed) = receiver.recv_blocking().expect("held permit must deliver");
        assert!(!failed);
        assert_eq!(names, ["ok.txt"]);
    }
    guard.wait_idle();
    assert_eq!(test_support::active_threads(), 0);

    // Once permits return to zero, a subsequent peek succeeds cleanly.
    drop(hook);
    let reused = network_peek::read_dir(path, 8);
    let (names, failed) = reused.recv_blocking().expect("reused permit must deliver");
    assert!(!failed);
    assert_eq!(names, ["ok.txt"]);
    guard.wait_idle();
    assert_eq!(test_support::active_threads(), 0);

    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let _ = std::fs::remove_dir_all(&root);
}
