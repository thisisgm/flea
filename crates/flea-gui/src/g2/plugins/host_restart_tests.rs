use super::*;
use crate::backend::{Event, Failure};
use gpui::{AppContext, TestAppContext};
use std::{cell::RefCell, rc::Rc};

struct Rig {
    host: gpui::Entity<Host>,
    outputs: Rc<RefCell<Vec<async_channel::Sender<Event>>>>,
}

// Every launch hands out a fresh test owner and keeps its output so the test can kill it.
fn rig(cx: &mut TestAppContext) -> Rig {
    let outputs = Rc::new(RefCell::new(Vec::new()));
    let held = outputs.clone();
    let host = cx.new(Host::new);
    host.update(cx, |host, cx| {
        host.restart.launch = Some(Box::new(move || {
            let (backend, _lines) = Backend::test_lines();
            held.borrow_mut().push(backend.test_output());
            Some(backend)
        }));
        assert!(host.start_backend(cx));
    });
    Rig { host, outputs }
}

fn crash(rig: &Rig, cx: &mut TestAppContext) {
    let output = rig.outputs.borrow().last().cloned().unwrap();
    let _ = output.try_send(Event::Drained);
    cx.run_until_parked();
}

fn launches(rig: &Rig) -> usize {
    rig.outputs.borrow().len()
}

#[gpui::test]
fn a_crashed_plugin_host_starts_again_after_a_doubling_delay(cx: &mut TestAppContext) {
    let rig = rig(cx);
    crash(&rig, cx);
    rig.host
        .read_with(cx, |host, _| assert!(host.backend.is_none()));
    cx.executor().advance_clock(Duration::from_millis(900));
    cx.run_until_parked();
    assert_eq!(launches(&rig), 1, "no start before the first delay");
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(launches(&rig), 2);
    rig.host
        .read_with(cx, |host, _| assert!(host.backend.is_some()));
    crash(&rig, cx);
    cx.executor().advance_clock(Duration::from_millis(1500));
    cx.run_until_parked();
    assert_eq!(launches(&rig), 2, "the second delay is longer");
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    assert_eq!(launches(&rig), 3);
}

#[gpui::test]
fn a_plugin_host_that_keeps_dying_stops_after_its_budget(cx: &mut TestAppContext) {
    let rig = rig(cx);
    for _ in 0..RESTARTS + 3 {
        crash(&rig, cx);
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
    }
    assert_eq!(launches(&rig), 1 + RESTARTS as usize);
    rig.host
        .read_with(cx, |host, _| assert!(host.backend.is_none()));
}

#[gpui::test]
fn a_late_failure_from_a_replaced_host_is_ignored(cx: &mut TestAppContext) {
    let rig = rig(cx);
    crash(&rig, cx);
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(launches(&rig), 2);
    let current = rig.host.read_with(cx, |host, _| host.restart.generation);
    rig.host.update(cx, |host, cx| {
        host.handle_event(
            Event::Failed(Failure {
                key: "late",
                detail: String::new(),
            }),
            current - 1,
            cx,
        )
    });
    cx.run_until_parked();
    rig.host
        .read_with(cx, |host, _| assert!(host.backend.is_some()));
}

#[test]
fn a_steady_host_resets_its_crash_budget() {
    let base = Instant::now();
    let mut restart = Restart::default();
    restart.attached_at(base);
    assert_eq!(
        restart.next_delay_at(base + Duration::from_secs(1)),
        Some(FIRST_DELAY),
        "first crash starts at the initial delay"
    );
    let second_start = base + Duration::from_secs(2);
    restart.attached_at(second_start);
    let just_short = second_start + STEADY - Duration::from_secs(1);
    assert_eq!(
        restart.next_delay_at(just_short),
        Some(FIRST_DELAY * 2),
        "crashing one second short of STEADY must keep climbing"
    );
    let steady_start = just_short + Duration::from_secs(1);
    restart.attached_at(steady_start);
    let just_past = steady_start + STEADY + Duration::from_secs(1);
    assert_eq!(
        restart.next_delay_at(just_past),
        Some(FIRST_DELAY),
        "running past STEADY must reset the crash budget"
    );
    // Exhaust all RESTARTS quick restarts, survive past STEADY on the last launch, then crash.
    let mut full = Restart::default();
    let mut at = base;
    for _ in 0..RESTARTS {
        full.attached_at(at);
        at += Duration::from_secs(1);
        assert!(full.next_delay_at(at).is_some());
        at += Duration::from_secs(1);
    }
    full.attached_at(at);
    assert_eq!(
        full.next_delay_at(at + STEADY + Duration::from_secs(1)),
        Some(FIRST_DELAY),
        "running past STEADY after using every restart must reset the budget"
    );
}

#[gpui::test]
fn the_first_request_starts_the_host_and_following_requests_reuse_it(cx: &mut TestAppContext) {
    let starts = Rc::new(RefCell::new(Vec::new()));
    let host = cx.new(Host::new);
    host.update(cx, |host, cx| {
        let starts = starts.clone();
        host.restart.launch = Some(Box::new(move || {
            let (backend, lines) = Backend::test_lines();
            starts
                .borrow_mut()
                .push(Box::new(lines) as Box<dyn FnMut() -> Option<String>>);
            Some(backend)
        }));
        assert!(host.backend.is_none());
        assert!(host.line(
            flea::ui_logic_plugin_settings::wire::request_line(10, "list", "", Vec::new()),
            cx
        ));
        assert!(host
            .request("plugin", flea::jsondoc::Json::Null, cx)
            .is_some());
    });
    let mut starts = starts.borrow_mut();
    assert_eq!(starts.len(), 1);
    assert!(starts[0]().unwrap().contains(r#""op":"list""#));
    assert!(starts[0]().unwrap().contains(r#""op":"runtime""#));
}
