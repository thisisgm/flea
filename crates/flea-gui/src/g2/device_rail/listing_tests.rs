//! tests/mount-listing.qml: a populated listing then an empty one, and nothing of the first carried into the second.
use super::listing::{Effect, Listing, POLL_MS, SAFETY_POLL_MS, TIMEOUT_MS};
use super::process::Outcome;
use super::source::Source;
use super::watch::WakeKind;
use super::watch_tests::CountingRunner;
use flea::jsondoc::Json;
use gpui::{AppContext, TestAppContext};
use std::{rc::Rc, time::Duration};

fn listed(body: &str) -> Outcome {
    Outcome {
        code: 0,
        stdout: body.into(),
        stderr: String::new(),
    }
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
fn first_error_or_timeout_retries_before_the_safety_poll() {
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
        assert_eq!(listing.due(retry + 1), Some(retry + SAFETY_POLL_MS));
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
    let advance = |ms| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };
    send.try_send(WakeKind::DEVICES).unwrap();
    cx.run_until_parked();
    assert_eq!(gio_starts(), 0);
    advance(300);
    send.try_send(WakeKind::MOUNTS).unwrap();
    cx.run_until_parked();
    assert_eq!(gio_starts(), 1);
    advance(POLL_MS - 301);
    assert_eq!(gio_starts(), 1);
    advance(1);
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
    assert_eq!(listing.due(34), Some(33 + SAFETY_POLL_MS));
}
