//! A share whose server stopped answering never holds the unmount slot, and a failed bridge ends its open at once.
use super::mount::{self, Effect, Mounts, Phase, Request};
use super::service::{Service, ServiceEvent};
use crate::g2::device_rail::{
    process::{Event, Handle, Job, KillProbe, Outcome, Runner},
    secret::Secret,
};
use flea::ui_logic_device_rail::{Kind, Note, RailEntry};
use gpui::{AppContext, Entity};
use std::{cell::RefCell, rc::Rc, time::Duration};

#[derive(Default)]
struct Hung {
    jobs: RefCell<Vec<(String, KillProbe, async_channel::Sender<Event>)>>,
}
impl Runner for Hung {
    fn start(&self, job: Job) -> Handle {
        let (handle, send, probe) = Handle::probed();
        self.jobs
            .borrow_mut()
            .push((job.argv.join(" "), probe, send));
        handle
    }
}

type Log = Rc<RefCell<Vec<(String, u64)>>>;

fn service(
    cx: &mut gpui::TestAppContext,
) -> (Rc<Hung>, Entity<Service>, Log, gpui::VisualTestContext) {
    let runner = Rc::new(Hung::default());
    let service = cx.new(|_| Service::new(runner.clone(), "/fixture-run".into(), String::new()));
    let said = Log::default();
    let log = said.clone();
    let mut cx = cx.add_empty_window();
    cx.update(|_, cx| {
        cx.subscribe(&service, move |_, event: &ServiceEvent, _| {
            if let Effect::Say { note, origin } = &event.0 {
                log.borrow_mut().push((note.english(), *origin));
            }
        })
        .detach()
    });
    (runner, service, said, cx)
}

fn share(label: &str) -> RailEntry {
    RailEntry {
        kind: Kind::Share,
        label: label.into(),
        path: format!("/mnt/{label}"),
        uri: format!("/mnt/{label}"),
        fstype: "fuse.rclone".into(),
        mounted: true,
        ..RailEntry::default()
    }
}

#[gpui::test]
fn l8_a_hung_share_unmount_says_busy_then_fails_and_frees_the_slot(cx: &mut gpui::TestAppContext) {
    let (runner, service, said, mut cx) = service(cx);
    let unmount = |label: &'static str, origin, cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            service.update(cx, |service, cx| {
                service.unmount(&share(label), "", origin, cx)
            })
        });
        cx.run_until_parked();
    };
    unmount("nas", 7, &mut cx);
    unmount("other", 9, &mut cx);
    assert_eq!(runner.jobs.borrow().len(), 1, "one release at a time");
    assert_eq!(
        said.take(),
        [("Still unmounting nas; wait for its result".to_string(), 9)]
    );
    cx.advance_clock(Duration::from_millis(15_001));
    cx.run_until_parked();
    assert!(runner.jobs.borrow()[0].1.killed());
    assert_eq!(
        said.take(),
        [(Note::new("network.unmount_failed", &[]).english(), 7)]
    );
    unmount("other", 9, &mut cx);
    assert_eq!(runner.jobs.borrow().len(), 2, "the slot is free");
    let answer = |job: usize, cx: &mut gpui::VisualTestContext| {
        let _ = runner.jobs.borrow()[job]
            .2
            .try_send(Event::Exited(Outcome::code(0)));
        cx.run_until_parked();
    };
    answer(0, &mut cx);
    assert!(said.borrow().is_empty(), "a late exit answers nothing");
    answer(1, &mut cx);
    assert_eq!(
        said.take(),
        [(Note::new("network.unmounted", &["other"]).english(), 9)]
    );
    cx.advance_clock(Duration::from_millis(15_001));
    cx.run_until_parked();
    assert!(
        said.borrow().is_empty(),
        "an answered release never expires"
    );
}

/// A card's open that is repairing its path and has asked for the bridge.
fn waiting_on_bridge() -> Mounts {
    let mut mounts = Mounts::default();
    mounts.open_share(
        Request {
            id: 4,
            uri: "smb://dan@nas/test".into(),
            label: "Share".into(),
            origin: 7,
            mounted: true,
            authenticated: false,
            password: Secret::default(),
            remember: false,
        },
        0,
    );
    let generation = mounts.generation;
    let root = "/run/user/1000/gvfs";
    let out = Outcome {
        stdout: format!("local path: {root}/smb-share:server=nas,share=test\n"),
        ..Outcome::default()
    };
    mounts.exited(generation, Phase::Info, &out, 1);
    let path = format!("{root}/smb-share:server=nas,share=test");
    let effects = mounts.peeked(generation, &path, &[], true, "gm", 2);
    let [mount::Effect::Peek { path: root, .. }] = effects.as_slice() else {
        panic!("the bridge root is read: {effects:?}");
    };
    let effects = mounts.peeked(generation, root, &[], true, "gm", 3);
    assert!(matches!(
        effects.as_slice(),
        [mount::Effect::EnsureBridge { .. }]
    ));
    assert!(mounts.busy());
    mounts
}

#[test]
fn l8_a_failed_bridge_ends_its_open_once_and_the_next_can_start() {
    for (key, args, failed) in [
        ("network.bridge_failed_timeout", vec!["Share"], true),
        ("network.another_opening", vec![], false),
    ] {
        let mut mounts = waiting_on_bridge();
        let generation = mounts.generation;
        let note = Note::new(key, &args);
        assert!(mounts.bridge_failed(generation - 1, &note).is_empty());
        assert!(mounts.busy(), "another open's bridge is not this one's");
        let effects = mounts.bridge_failed(generation, &note);
        assert!(
            matches!(
                effects.as_slice(),
                [Effect::Completed { id: 4, error: Some(error), args: said, connect_failed, .. }]
                    if *error == key && *said == args && *connect_failed == failed
            ),
            "{effects:?}"
        );
        assert!(!mounts.busy());
        assert!(
            mounts.tick(100_000).is_empty(),
            "no second, contradictory error follows"
        );
    }
}

#[gpui::test]
fn l8_a_second_pane_waiting_for_the_same_bridge_is_told(cx: &mut gpui::TestAppContext) {
    let (_runner, service, said, mut cx) = service(cx);
    let ensure = |generation, origin| Effect::EnsureBridge {
        generation,
        path: "/fixture-run/gvfs/smb-share:server=nas,share=data".into(),
        label: "Data".into(),
        origin,
    };
    cx.update(|_, cx| {
        service.update(cx, |service, cx| {
            let now = service.now(cx);
            service.apply(vec![ensure(1, 7), ensure(2, 7), ensure(3, 9)], now, cx)
        })
    });
    cx.run_until_parked();
    assert_eq!(
        said.take(),
        [(Note::new("network.another_opening", &[]).english(), 9)],
        "only the pane that is not already waiting hears it"
    );
}
