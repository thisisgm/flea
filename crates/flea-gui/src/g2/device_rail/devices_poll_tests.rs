use super::{
    devices::{Devices, Effect, Proc, POLL_MS},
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
