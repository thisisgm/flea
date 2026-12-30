//! A ticked password that was not saved is said to be unsaved, and no save outlives the window that asked for it.
use super::{
    mount::{Effect, Mounts, Phase, Request},
    remember_tests::{request, Recorder},
    service::{Service, ServiceEvent},
};
use crate::g2::device_rail::{
    process::{Event, Job, Outcome, Runner, ThreadRunner},
    secret::Secret,
};
use flea::ui_logic_device_rail::Note;
use gpui::{AppContext, Entity, TestAppContext};
use std::{cell::RefCell, rc::Rc, time::Duration};

const SHARE: &str = "smb://gm@nas.local/media";
const ROOT: &str = "smb://gm@nas.local/";
const PLAIN: &str = "/fixture/media";
// Named for no user, so the address's own login is checked by a peek before it opens.
const PEEKED: &str = "/run/user/1000/gvfs/smb-share:server=nas.local,share=media";

fn out(code: i32, stdout: &str) -> Outcome {
    Outcome {
        code,
        stdout: stdout.into(),
        stderr: String::new(),
    }
}

/// Every effect after `request`'s first job ends with `code` and the location then answers as mounted at `path`.
fn opened(request: Request, code: i32, path: &str) -> Vec<Effect> {
    let mut mounts = Mounts {
        auth_binary: "/fixture/auth".into(),
        ..Mounts::default()
    };
    let root = request.uri == ROOT;
    let first = match &mounts.open_share(request, 0)[..] {
        [Effect::Run { phase, .. }] => *phase,
        other => panic!("one job expected, got {other:?}"),
    };
    let generation = mounts.generation;
    let mut seen = mounts.exited(generation, first, &out(code, ""), 1);
    if root {
        seen.extend(mounts.exited(generation, Phase::Info, &out(0, "type: directory\n"), 2));
        seen.extend(mounts.exited(generation, Phase::Shares, &out(0, "media\n"), 3));
    } else {
        let info = out(0, &format!("local path: {path}\n"));
        seen.extend(mounts.exited(generation, Phase::Info, &info, 2));
        seen.extend(mounts.peeked(generation, path, &[], false, "gm", 3));
        seen.extend(mounts.bridge_ready(generation, path, 4));
    }
    let landed = |e: &Effect| matches!(e, Effect::Open { .. } | Effect::Shares { .. });
    assert_eq!(seen.iter().filter(|e| landed(e)).count(), 1, "{seen:?}");
    seen
}

fn unsaved(effects: &[Effect]) -> usize {
    effects
        .iter()
        .filter(|e| matches!(e, Effect::NotRemembered { origin: 4 }))
        .count()
}

fn stored(effects: &[Effect]) -> bool {
    effects.iter().any(|e| matches!(e, Effect::Store { .. }))
}

// `gio mount` exits 2, "Location is already mounted", so no server checked the password.
#[test]
fn a_ticked_password_is_said_to_be_unsaved_when_the_location_was_already_mounted() {
    for (uri, path) in [(SHARE, PLAIN), (SHARE, PEEKED), (ROOT, "")] {
        let effects = opened(request(uri, true), 2, path);
        assert_eq!(unsaved(&effects), 1, "{uri} {path}: {effects:?}");
        assert!(!stored(&effects), "an unchecked password is never saved");
        assert_eq!(unsaved(&opened(request(uri, false), 2, path)), 0, "{uri}");
    }
}

#[test]
fn a_password_that_was_saved_or_never_typed_is_not_called_unsaved() {
    for (uri, path) in [(SHARE, PLAIN), (SHARE, PEEKED), (ROOT, "")] {
        let effects = opened(request(uri, true), 0, path);
        assert!(stored(&effects));
        assert_eq!(unsaved(&effects), 0, "the save itself reports: {uri}");
        let kept = opened(request(uri, true), 1, path);
        assert_eq!(unsaved(&kept), 0, "the keyring answered first: {uri}");
        for code in [0, 2] {
            let mut empty = request(uri, true);
            empty.authenticated = false;
            empty.password = Secret::new();
            assert_eq!(unsaved(&opened(empty, code, path)), 0, "{uri} {code}");
        }
    }
}

#[test]
fn a_connect_that_fails_says_only_that() {
    for (uri, code) in [(SHARE, 1), (SHARE, 2), (ROOT, 2), (SHARE, 77), (SHARE, 124)] {
        let mut mounts = Mounts::default();
        mounts.open_share(request(uri, true), 0);
        let generation = mounts.generation;
        let mut seen = mounts.exited(generation, Phase::Auth, &out(code, ""), 1);
        seen.extend(mounts.exited(generation, Phase::Info, &out(2, ""), 2));
        seen.extend(mounts.exited(generation, Phase::Shares, &out(2, ""), 3));
        let failed = |e: &Effect| matches!(e, Effect::Completed { error: Some(_), .. });
        assert_eq!(seen.iter().filter(|e| failed(e)).count(), 1, "{seen:?}");
        assert_eq!(unsaved(&seen), 0, "{uri} {code}");
    }
    let mut mounts = Mounts::default();
    mounts.open_share(request(SHARE, true), 0);
    let generation = mounts.generation;
    let mut seen = mounts.exited(generation, Phase::Auth, &out(2, ""), 1);
    let info = out(0, &format!("local path: {PLAIN}\n"));
    seen.extend(mounts.exited(generation, Phase::Info, &info, 2));
    let note = Note::new("network.bridge_failed_timeout", &["Media"]);
    seen.extend(mounts.bridge_failed(generation, &note));
    seen.extend(mounts.bridge_ready(generation, PLAIN, 3));
    assert_eq!(unsaved(&seen), 0, "nothing opened: {seen:?}");
}

fn service(runner: Rc<dyn Runner>, cx: &mut TestAppContext) -> Entity<Service> {
    cx.new(|_| Service::new(runner, "/fixture/runtime".into(), "/usr/bin/true".into()))
}

/// The origins told that their password was not saved.
fn told(service: &Entity<Service>, cx: &mut TestAppContext) -> Rc<RefCell<Vec<u64>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let heard = seen.clone();
    cx.update(|cx| {
        cx.subscribe(service, move |_, event: &ServiceEvent, _| {
            if let Effect::NotRemembered { origin } = event.0 {
                heard.borrow_mut().push(origin);
            }
        })
        .detach()
    });
    seen
}

#[gpui::test]
fn a_newer_save_ends_the_one_still_waiting_and_shutdown_ends_the_last(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let service = service(recorder.clone(), cx);
    let told = told(&service, cx);
    let answer = |job: usize, code: i32, stdout: &str| {
        let sent = recorder.answers.borrow()[job].try_send(Event::Exited(out(code, stdout)));
        sent.unwrap();
    };
    let killed = |job: usize| recorder.probes.borrow()[job].killed();
    // Each open runs the helper, gio info and the save, in that order.
    for (origin, share) in [(4, "media"), (5, "music")] {
        let at = recorder.jobs.borrow().len();
        let mut request = request(&format!("smb://gm@nas.local/{share}"), true);
        request.origin = origin;
        service.update(cx, |v, cx| v.open_share(request, 0, cx));
        answer(at, 0, "");
        cx.run_until_parked();
        assert_eq!(recorder.jobs.borrow()[at + 2][3], "secret-tool");
        answer(at + 1, 0, &format!("local path: /fixture/{share}\n"));
        cx.run_until_parked();
    }
    assert!(killed(2), "a replaced save must not be left running");
    assert!(!killed(5));
    answer(2, -1, "");
    cx.run_until_parked();
    assert_eq!(*told.borrow(), [4], "the first pane hears its loss");
    let closing = service.update(cx, |v, cx| v.shutdown(cx));
    assert!(killed(5));
    cx.run_until_parked();
    assert!(!closing.is_ready(), "shutdown waits for the killed save");
    answer(5, -1, "");
    cx.run_until_parked();
    assert!(closing.is_ready(), "and for nothing else");
    assert_eq!(*told.borrow(), [4], "a closing window says nothing");
}

#[gpui::test]
async fn overlapping_saves_leave_no_process_for_shutdown_to_wait_on(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let service = service(Rc::new(ThreadRunner), cx);
    let closing = service.update(cx, |v, cx| {
        for origin in 0..3 {
            v.store(Job::plain(&["sleep", "30"]), origin, cx);
        }
        v.shutdown(cx)
    });
    let started = std::time::Instant::now();
    closing.await;
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[gpui::test]
fn a_replaced_save_still_reports_when_the_newer_save_finishes_first(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let service = service(recorder.clone(), cx);
    let told = told(&service, cx);
    let answer = |job: usize, code: i32| {
        recorder.answers.borrow()[job]
            .try_send(Event::Exited(out(code, "")))
            .unwrap();
    };
    service.update(cx, |v, cx| {
        v.store(Job::plain(&["secret-tool", "store"]), 4, cx);
        v.store(Job::plain(&["secret-tool", "store"]), 5, cx);
    });
    assert!(recorder.probes.borrow()[0].killed());
    // Save B exits cleanly first, clearing the slot before save A's killed exit arrives.
    answer(1, 0);
    cx.run_until_parked();
    assert!(told.borrow().is_empty());
    answer(0, -1);
    cx.run_until_parked();
    assert_eq!(*told.borrow(), [4]);
}
