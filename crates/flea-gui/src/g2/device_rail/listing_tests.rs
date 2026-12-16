//! tests/mount-listing.qml: a populated listing then an empty one, and nothing of the first carried into the second.
use super::devices::{LIST_TIMEOUT_MS, POLL_MS as DEVICE_POLL_MS};
use super::devices_poll_tests::{empty_devices, HeldLists};
use super::listing::{Effect, Listing, MAX_RETRIES, POLL_MS, TIMEOUT_MS};
use super::process::{Outcome, MISSING};
use super::source::Source;
use super::watch::{WakeKind, WatchEvent};
use super::watch_tests::CountingRunner;
use flea::jsondoc::Json;
use gpui::{AppContext, TestAppContext};
use std::{rc::Rc, time::Duration};

const IDLE_WAIT_MS: u64 = 60_000;
const MISSING_WAIT_MS: u64 = 10 * 60_000;

fn listed(body: &str) -> Outcome {
    Outcome {
        code: 0,
        stdout: body.into(),
        stderr: String::new(),
    }
}

fn advance(cx: &TestAppContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

#[test]
fn empty_listing_arrives_empty_and_carries_nothing() {
    let mut listing = Listing::new();
    assert!(
        matches!(&listing.poll(0)[..], [Effect::Start(job)] if job.argv == ["gio", "mount", "-li"])
    );
    let effects = listing.exited(
        &listed("Mount(0): share on fixture -> smb://fixture/share/\n"),
        10,
    );
    assert!(matches!(&effects[..], [Effect::Listed]));
    assert!(
        listing.text.contains("smb://fixture/share/"),
        "populated=share"
    );
    listing.poll(60);
    let effects = listing.exited(&listed(""), 70);
    assert!(matches!(&effects[..], [Effect::Listed]));
    assert_eq!(listing.text, "", "empty=none carried=none");
}

#[test]
fn a_poll_mid_listing_runs_when_it_ends() {
    let mut listing = Listing::new();
    listing.poll(0);
    assert!(listing.poll(5).is_empty());
    let effects = listing.exited(&listed("a"), 10);
    assert!(matches!(&effects[..], [Effect::Listed, Effect::Start(_)]));
}

#[test]
fn a_timed_out_listing_keeps_the_last_good_one() {
    let mut listing = Listing::new();
    listing.poll(0);
    listing.exited(&listed("good"), 10);
    listing.poll(20);
    assert!(listing
        .tick(20 + TIMEOUT_MS)
        .iter()
        .any(|e| matches!(e, Effect::Kill)));
    let effects = listing.exited(&listed("partial"), 20 + TIMEOUT_MS + 1);
    assert!(
        !effects.iter().any(|e| matches!(e, Effect::Listed)),
        "a killed listing is never reported"
    );
    assert_eq!(listing.text, "good");
    assert!(listing.answered);
}

#[test]
fn running_listing_waits_only_on_its_timeout_and_never_starts_a_second_poll() {
    let mut listing = Listing::new();
    assert!(matches!(&listing.tick(0)[..], [Effect::Start(_)]));
    let late = POLL_MS + 1;
    assert_eq!(
        listing.due(late),
        Some(TIMEOUT_MS),
        "a running listing schedules nothing before its own timeout"
    );
    assert!(listing.poll(1).is_empty(), "no second gio while one runs");
    // The exit lands well before POLL_MS, so only the poll asked for mid-listing can start the next one.
    let effects = listing.exited(&listed(""), 2);
    assert!(
        matches!(&effects[..], [Effect::Listed, Effect::Start(_)]),
        "the poll asked for mid-listing runs as the listing ends"
    );
    let mut quiet = Listing::new();
    quiet.tick(0);
    assert!(
        matches!(&quiet.exited(&listed(""), 2)[..], [Effect::Listed]),
        "with no ask, an exit before POLL_MS starts nothing"
    );
}

#[test]
fn first_error_or_timeout_retries_until_a_listing_answers() {
    for timed_out in [false, true] {
        let mut listing = Listing::new();
        listing.event_driven = true;
        listing.tick(0);
        let outcome = if timed_out {
            assert!(matches!(&listing.tick(TIMEOUT_MS)[..], [Effect::Kill]));
            listed("partial")
        } else {
            Outcome {
                code: 1,
                ..listed("partial")
            }
        };
        let finished = TIMEOUT_MS + 1;
        assert!(listing.exited(&outcome, finished).is_empty());
        assert!(listing.answered);
        assert!(listing.text.is_empty());
        let retry = finished + POLL_MS;
        assert_eq!(listing.due(finished), Some(retry));
        assert!(listing.tick(retry - 1).is_empty());
        assert!(matches!(&listing.tick(retry)[..], [Effect::Start(_)]));
        assert!(matches!(
            &listing.exited(&listed("recovered"), retry + 1)[..],
            [Effect::Listed]
        ));
        assert_eq!(listing.text, "recovered");
        assert_eq!(
            listing.due(retry + 1),
            None,
            "an armed watch keeps no idle timer"
        );
    }
}

#[test]
fn a_mount_poll_preserves_the_device_followup() {
    let mut listing = Listing::new();
    listing.event_driven = true;
    listing.follow_device_wake(0);
    assert!(matches!(&listing.poll(300)[..], [Effect::Start(_)]));
    listing.exited(&listed(""), 301);
    assert!(listing.tick(POLL_MS - 1).is_empty());
    assert!(
        matches!(&listing.tick(POLL_MS)[..], [Effect::Start(job)] if job.argv == ["gio", "mount", "-li"])
    );
}

#[gpui::test]
fn a_mount_wake_preserves_the_source_device_followup(cx: &mut TestAppContext) {
    let runner = Rc::new(CountingRunner::default());
    let (send, wakes) = async_channel::unbounded();
    let source = cx.new(|_| {
        Source::new(runner.clone(), Some("testhost".into()), &Json::Null).with_watch_wakes(wakes)
    });
    source.update(cx, |source, cx| source.set_polling(true, cx));
    send.try_send(WatchEvent::Armed).unwrap();
    cx.run_until_parked();
    runner.started.borrow_mut().clear();

    let gio_starts = || {
        runner
            .started
            .borrow()
            .iter()
            .filter(|p| *p == "gio")
            .count()
    };
    send.try_send(WatchEvent::Wake(WakeKind::DEVICES)).unwrap();
    cx.run_until_parked();
    assert_eq!(gio_starts(), 0);
    advance(cx, 300);
    send.try_send(WatchEvent::Wake(WakeKind::MOUNTS)).unwrap();
    cx.run_until_parked();
    assert_eq!(gio_starts(), 1);
    advance(cx, POLL_MS - 301);
    assert_eq!(gio_starts(), 1);
    advance(cx, 1);
    assert_eq!(gio_starts(), 2);
}

#[test]
fn closing_cancels_the_device_followup() {
    let mut listing = Listing::new();
    listing.event_driven = true;
    listing.tick(0);
    listing.exited(&listed(""), 1);

    listing.follow_device_wake(30);
    listing.refresh_on_activation(31);
    listing.active = false;
    assert!(listing.tick(32).is_empty());
    assert_eq!(listing.due(32), None);
    listing.active = true;
    listing.tick(33);
    listing.exited(&listed(""), 34);
    assert_eq!(listing.due(34), None);
}

#[gpui::test]
fn armed_device_source_retries_bad_listings_until_success(cx: &mut TestAppContext) {
    for prior_success in [false, true] {
        for (outcome, timed_out) in [
            (
                Outcome {
                    code: 1,
                    ..empty_devices()
                },
                false,
            ),
            (listed("not JSON"), false),
            (listed(r#"{"blockdevices":null}"#), false),
            (empty_devices(), true),
        ] {
            let runner = Rc::new(HeldLists::default());
            let source =
                cx.new(|_| Source::new(runner.clone(), Some("testhost".into()), &Json::Null));
            source.update(cx, |source, cx| {
                source.set_polling(true, cx);
                assert!(source.devices.event_driven);
            });
            if prior_success {
                runner.finish(0);
                cx.run_until_parked();
                source.update(cx, |source, cx| source.poll_now(cx));
            }
            assert_eq!(runner.starts(), usize::from(prior_success) + 1);
            let failed = runner.starts() - 1;
            if timed_out {
                advance(cx, LIST_TIMEOUT_MS);
                source.update(cx, |source, _| assert!(source.devices.list_timed_out));
            }
            runner.answer(failed, outcome);
            cx.run_until_parked();
            advance(cx, DEVICE_POLL_MS - 1);
            assert_eq!(runner.starts(), failed + 1);
            advance(cx, 1);
            assert_eq!(runner.starts(), failed + 2);
            runner.finish(failed + 1);
            cx.run_until_parked();
            for _ in 0..2 {
                advance(cx, IDLE_WAIT_MS);
                assert_eq!(runner.starts(), failed + 2);
            }
        }
    }
}

#[gpui::test]
fn source_polls_until_the_worker_arms_and_after_the_channel_closes(cx: &mut TestAppContext) {
    for arms in [false, true] {
        let runner = Rc::new(CountingRunner::default());
        let (send, events) = async_channel::unbounded();
        let source = cx.new(|_| {
            Source::new(runner.clone(), Some("testhost".into()), &Json::Null)
                .with_watch_wakes(events)
        });
        let count = |program| {
            runner
                .started
                .borrow()
                .iter()
                .filter(|p| p.as_str() == program)
                .count()
        };
        source.update(cx, |source, cx| {
            source.set_polling(true, cx);
            assert!(!source.devices.event_driven);
        });
        cx.run_until_parked();
        assert_eq!((count("lsblk"), count("gio")), (1, 1));
        advance(cx, DEVICE_POLL_MS);
        assert_eq!((count("lsblk"), count("gio")), (2, 2));
        if arms {
            send.try_send(WatchEvent::Armed).unwrap();
            source.update(cx, |source, _| assert!(!source.devices.event_driven));
            cx.run_until_parked();
            source.update(cx, |source, _| assert!(source.devices.event_driven));
            assert_eq!((count("lsblk"), count("gio")), (3, 3));
            advance(cx, DEVICE_POLL_MS);
            assert_eq!((count("lsblk"), count("gio")), (3, 3));
        }
        drop(send);
        cx.run_until_parked();
        source.update(cx, |source, _| assert!(!source.devices.event_driven));
        let before = (count("lsblk"), count("gio"));
        advance(cx, DEVICE_POLL_MS);
        assert_eq!((count("lsblk"), count("gio")), (before.0 + 1, before.1 + 1));
    }
}

#[test]
fn a_missing_gio_is_asked_again_only_when_a_window_returns() {
    for event_driven in [false, true] {
        let mut listing = Listing::new();
        listing.event_driven = event_driven;
        assert!(matches!(&listing.tick(0)[..], [Effect::Start(_)]));
        let missing = Outcome {
            code: MISSING,
            ..Outcome::default()
        };
        assert!(listing.exited(&missing, 1).is_empty());
        assert_eq!(listing.due(1), None, "no timer while gio is not installed");
        let later = MISSING_WAIT_MS;
        assert!(listing.tick(later).is_empty());
        assert!(matches!(
            &listing.refresh_on_activation(later)[..],
            [Effect::Start(_)]
        ));
        assert!(matches!(
            &listing.exited(&listed("recovered"), later + 1)[..],
            [Effect::Listed]
        ));
        assert_eq!(
            listing.due(later + 1),
            (!event_driven).then_some(later + POLL_MS)
        );
    }
}

#[test]
fn a_held_event_driven_listing_retries_a_transient_failure_until_the_cap() {
    let mut listing = Listing::new();
    listing.event_driven = true;
    listing.tick(0);
    assert!(matches!(
        &listing.exited(&listed("good"), 1)[..],
        [Effect::Listed]
    ));
    assert_eq!(listing.due(1), None);
    let failed = |code: i32| Outcome {
        code,
        ..listed("partial")
    };
    assert!(matches!(&listing.poll(10)[..], [Effect::Start(_)]));
    assert!(listing.exited(&failed(1), 11).is_empty());
    let mut at = 11;
    for retry in 1..=MAX_RETRIES {
        let due = at + POLL_MS;
        assert_eq!(listing.due(at), Some(due), "retry {retry}");
        assert!(listing.tick(due - 1).is_empty());
        assert!(matches!(&listing.tick(due)[..], [Effect::Start(_)]));
        assert!(listing.exited(&failed(1), due + 1).is_empty());
        at = due + 1;
    }
    assert_eq!(listing.due(at), None, "retries stop after the cap");
    assert!(listing.tick(at + 10 * POLL_MS).is_empty());
    assert!(matches!(&listing.poll(at)[..], [Effect::Start(_)]));
    assert!(matches!(
        &listing.exited(&listed("recovered"), at + 1)[..],
        [Effect::Listed]
    ));
    assert_eq!(listing.due(at + 1), None);
    let start = at + 2 * POLL_MS;
    assert!(matches!(&listing.poll(start)[..], [Effect::Start(_)]));
    assert!(listing
        .tick(start + TIMEOUT_MS)
        .iter()
        .any(|e| matches!(e, Effect::Kill)));
    assert!(listing
        .exited(&listed("partial"), start + TIMEOUT_MS + 1)
        .is_empty());
    assert_eq!(
        listing.due(start + TIMEOUT_MS + 1),
        Some(start + TIMEOUT_MS + 1 + POLL_MS)
    );
    let recovered = start + 4 * POLL_MS;
    assert!(matches!(&listing.poll(recovered)[..], [Effect::Start(_)]));
    assert!(matches!(
        &listing.exited(&listed("recovered"), recovered + 1)[..],
        [Effect::Listed]
    ));
    assert!(matches!(
        &listing.poll(recovered + 2 * POLL_MS)[..],
        [Effect::Start(_)]
    ));
    let missing = Outcome {
        code: MISSING,
        ..Outcome::default()
    };
    assert!(listing
        .exited(&missing, recovered + 2 * POLL_MS + 1)
        .is_empty());
    assert_eq!(listing.due(recovered + 2 * POLL_MS + 1), None);
}
