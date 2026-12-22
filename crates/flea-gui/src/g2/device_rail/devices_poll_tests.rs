use super::{
    devices::{Devices, Effect, Proc, POLL_MS},
    listing::{self, Listing, MAX_RETRIES},
    process::{Event, Handle, Job, Outcome, Runner, MISSING},
    source::Source,
    watch::{WakeKind, WatchEvent},
};
use async_channel::Sender;
use flea::jsondoc::Json;
use gpui::{AppContext, TestAppContext};
use std::{cell::RefCell, rc::Rc};

const RETRY_WAIT_MS: u64 = POLL_MS * 12;

#[derive(Default)]
pub(super) struct HeldLists(RefCell<Vec<Sender<Event>>>);

pub(super) fn empty_devices() -> Outcome {
    Outcome {
        stdout: r#"{"blockdevices":[]}"#.into(),
        ..Outcome::default()
    }
}

impl HeldLists {
    pub(super) fn finish(&self, index: usize) {
        self.answer(index, empty_devices());
    }

    pub(super) fn answer(&self, index: usize, outcome: Outcome) {
        self.0.borrow()[index]
            .try_send(Event::Exited(outcome))
            .unwrap();
    }

    fn answered(&self, index: usize) -> bool {
        let sender = &self.0.borrow()[index];
        sender.is_closed() || !sender.is_empty()
    }

    pub(super) fn starts(&self) -> usize {
        self.0.borrow().len()
    }
}

impl Runner for HeldLists {
    fn start(&self, job: Job) -> Handle {
        let (handle, send) = Handle::detached();
        if job.argv[0] == "lsblk" {
            self.0.borrow_mut().push(send);
        } else {
            send.try_send(Event::Exited(Outcome::default())).unwrap();
        }
        handle
    }
}

#[gpui::test]
fn lsblk_exit_consumes_one_queued_watch_refresh(cx: &mut TestAppContext) {
    let calls = Rc::new(HeldLists::default());
    let (send, wakes) = async_channel::unbounded();
    let source = cx.new(|_| {
        Source::new(calls.clone(), Some("testhost".into()), &Json::Null).with_watch_wakes(wakes)
    });
    source.update(cx, |source, cx| source.set_polling(true, cx));
    cx.run_until_parked();
    calls.finish(0);
    cx.run_until_parked();
    send.try_send(WatchEvent::Armed).unwrap();
    cx.run_until_parked();
    assert_eq!(calls.starts(), 2);

    send.try_send(WatchEvent::Wake(WakeKind::ALL)).unwrap();
    send.try_send(WatchEvent::Wake(WakeKind::ALL)).unwrap();
    cx.run_until_parked();
    assert_eq!(calls.starts(), 2);

    calls.finish(1);
    cx.run_until_parked();
    assert_eq!(calls.starts(), 3);

    calls.finish(2);
    cx.run_until_parked();
    assert_eq!(calls.starts(), 3);
}

#[test]
fn mount_after_idle_defers_the_stale_poll_deadline() {
    let mut devices = Devices::new("testhost");
    devices.event_driven = true;
    devices.tick(0);
    devices.list_exited(&Outcome {
        stdout: concat!(
            r#"{"blockdevices":[{"name":"sdb1","type":"part","fstype":"ext4","#,
            r#""label":"Backup","mountpoints":[null],"rm":true}]}"#
        )
        .into(),
        ..Outcome::default()
    });
    let now = POLL_MS * 3;
    assert_eq!(devices.deadline(), None);
    assert!(matches!(
        &devices.activate(0)[..],
        [Effect::Start(Proc::Mount, _)]
    ));
    devices.resume_operation_polling(now);
    assert_eq!(devices.deadline(), Some(now + POLL_MS));
    assert!(devices.tick(now + 1).is_empty());
    assert!(matches!(
        &devices.mount_exited(&Outcome::default(), now + 2)[..],
        [Effect::Start(Proc::List, _)]
    ));
}

#[gpui::test]
fn a_missing_lsblk_stops_its_retries_until_a_window_returns(cx: &mut TestAppContext) {
    for armed in [false, true] {
        let calls = Rc::new(HeldLists::default());
        let (_send, wakes) = async_channel::unbounded();
        let source = cx.new(|_| {
            let source = Source::new(calls.clone(), Some("testhost".into()), &Json::Null);
            if armed {
                source.with_watch_wakes(wakes)
            } else {
                source
            }
        });
        source.update(cx, |source, cx| source.set_polling(true, cx));
        cx.run_until_parked();
        assert_eq!(calls.starts(), 1);
        calls.answer(
            0,
            Outcome {
                code: MISSING,
                ..Outcome::default()
            },
        );
        cx.run_until_parked();
        for _ in 0..5 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(RETRY_WAIT_MS));
            cx.run_until_parked();
        }
        assert_eq!(
            calls.starts(),
            1,
            "armed {armed}: no lsblk retry while it is missing"
        );
        source.update(cx, |source, cx| source.on_window_activated(cx));
        cx.run_until_parked();
        assert_eq!(
            calls.starts(),
            2,
            "armed {armed}: a returning window asks again"
        );
    }
}

#[gpui::test]
fn a_failing_lsblk_parks_after_its_retries_until_an_event_or_a_window_return(
    cx: &mut TestAppContext,
) {
    for armed in [false, true] {
        let calls = Rc::new(HeldLists::default());
        let (send, wakes) = async_channel::unbounded();
        let source = cx.new(|_| {
            Source::new(calls.clone(), Some("testhost".into()), &Json::Null).with_watch_wakes(wakes)
        });
        source.update(cx, |source, cx| source.set_polling(true, cx));
        cx.run_until_parked();
        if armed {
            send.try_send(WatchEvent::Armed).unwrap();
            cx.run_until_parked();
        }
        let fail_until_parked = |cx: &mut TestAppContext| {
            let first = calls.starts();
            for _ in 0..=MAX_RETRIES + 5 {
                let failed = Outcome {
                    code: 1,
                    ..Outcome::default()
                };
                let running = calls.starts() - 1;
                if !calls.answered(running) {
                    calls.answer(running, failed);
                }
                cx.run_until_parked();
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(POLL_MS));
                cx.run_until_parked();
            }
            let parked = calls.starts();
            assert_eq!(parked - first, MAX_RETRIES as usize, "armed {armed}");
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(RETRY_WAIT_MS));
            cx.run_until_parked();
            assert_eq!(calls.starts(), parked, "armed {armed}: parked");
            source.update(cx, |source, _| {
                assert_eq!(source.devices.deadline(), None, "armed {armed}: no timer");
            });
            parked
        };
        if armed {
            // The ask queued while the first list ran starts the count over.
            calls.answer(0, empty_devices());
            cx.run_until_parked();
        }
        let parked = fail_until_parked(cx);
        source.update(cx, |source, cx| source.on_window_activated(cx));
        cx.run_until_parked();
        assert_eq!(calls.starts(), parked + 1, "a returning window asks again");
        let parked = fail_until_parked(cx);
        send.try_send(WatchEvent::Wake(WakeKind::DEVICES)).unwrap();
        cx.run_until_parked();
        assert_eq!(calls.starts(), parked + 1, "a device event asks again");
    }
}

#[test]
fn a_first_listing_that_keeps_failing_parks_until_something_asks_again() {
    for event_driven in [false, true] {
        let mut listing = Listing::new();
        listing.event_driven = event_driven;
        let failed = Outcome {
            code: 1,
            ..Outcome::default()
        };
        // An asked listing gets the whole count again, whether a mount event or a window's return asked.
        for asked in 0..3 {
            let start = asked * RETRY_WAIT_MS;
            let effects = match asked {
                0 => listing.tick(start),
                1 => listing.poll(start),
                _ => listing.refresh_on_activation(start),
            };
            assert!(
                matches!(&effects[..], [listing::Effect::Start(_)]),
                "ask {asked}"
            );
            let mut at = start + 1;
            listing.exited(&failed, at);
            for retry in 1..=MAX_RETRIES {
                assert_eq!(listing.due(at), Some(at + POLL_MS), "retry {retry}");
                at += POLL_MS;
                assert!(matches!(&listing.tick(at)[..], [listing::Effect::Start(_)]));
                listing.exited(&failed, at);
            }
            assert_eq!(listing.due(at), None, "parked, so no timer is armed");
            assert!(listing.tick(at + POLL_MS).is_empty());
        }
    }
}
