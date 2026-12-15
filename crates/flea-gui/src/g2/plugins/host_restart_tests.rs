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
    for round in 0..2u64 {
        let start = base + Duration::from_secs(round * 600);
        restart.attached_at(start);
        for step in 1..=RESTARTS {
            let expected = FIRST_DELAY
                .saturating_mul(1 << (step - 1).min(16))
                .min(LAST_DELAY);
            assert_eq!(
                restart.next_delay_at(start + STEADY),
                Some(expected),
                "round {round} crash {step}"
            );
        }
        assert_eq!(restart.next_delay_at(start + STEADY), None);
    }
    let mut quick = Restart::default();
    quick.attached_at(base);
    let before = base + STEADY - Duration::from_secs(1);
    for _ in 0..RESTARTS {
        assert!(quick.next_delay_at(before).is_some());
    }
    assert_eq!(quick.next_delay_at(before), None);
}
