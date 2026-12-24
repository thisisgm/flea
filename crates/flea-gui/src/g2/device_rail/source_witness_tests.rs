//! The launch's own lsblk answer stands in for the rail's first two lists until something changes.
use super::*;
use crate::dirwake::tests::{scratch, Scratch};
use crate::g2::device_rail::{
    devices::POLL_MS,
    devices_poll_tests::HeldLists,
    watch::{WakeKind, WatchEvent},
};
use flea::jsondoc::Json;
use gpui::{AppContext, TestAppContext};
use std::{rc::Rc, time::Duration};

const DRIVES: &str = r#"{"blockdevices":[]}"#;

/// One sandbox with the three files a witness reads; udev is idle until `busy` makes its queue file.
struct Fixture(Scratch);

impl Fixture {
    fn new(tag: &str) -> Self {
        let fixture = Self(scratch(tag));
        fixture.file("events", "41\n");
        fixture.file("mounts", "22 1 0:20 / / rw - btrfs /dev/root rw\n");
        fixture
    }

    fn file(&self, name: &str, text: &str) {
        std::fs::write(self.0.path().join(name), text).unwrap();
    }

    fn witness(&self) -> Option<Witness> {
        Witness::at(Places {
            events: self.0.path().join("events"),
            mounts: self.0.path().join("mounts"),
            queue: self.0.path().join("queue"),
        })
    }
}

#[test]
fn a_witness_holds_until_an_event_a_mount_or_a_busy_udev() {
    for (file, text) in [
        ("events", "42\n"),
        ("mounts", "23 1 8:17 / /mnt rw - ext4 /dev/sdb1 rw\n"),
        ("queue", ""),
    ] {
        let fixture = Fixture::new("rail-witness");
        let witness = fixture.witness().expect("an idle machine has a witness");
        assert!(witness.holds());
        fixture.file(file, text);
        assert!(!witness.holds(), "{file} changed");
    }
}

#[test]
fn a_busy_or_unreadable_machine_has_no_witness() {
    let busy = Fixture::new("rail-witness-busy");
    busy.file("queue", "");
    assert!(busy.witness().is_none());
    let blind = Fixture::new("rail-witness-blind");
    blind.file("events", "");
    assert!(blind.witness().is_none());
}

// Mounts a seeded rail whose watch arms after `change`, and counts the lsblk runs up to and after that.
fn lists(change: Option<&str>, witnessed: bool, cx: &mut TestAppContext) -> (usize, usize) {
    let fixture = Fixture::new("rail-witness-source");
    let calls = Rc::new(HeldLists::default());
    let (send, wakes) = async_channel::unbounded();
    let seed = Seed {
        listing: DRIVES.into(),
        hostname: "testhost".into(),
        witness: fixture.witness().filter(|_| witnessed),
    };
    let source = cx.new(|_| {
        let mut source = Source::new(calls.clone(), Some("testhost".into()), &Json::Null)
            .with_watch_wakes(wakes);
        source.seed(seed);
        source
    });
    source.update(cx, |source, cx| source.set_polling(true, cx));
    cx.run_until_parked();
    let opened = calls.starts();
    if let Some(file) = change {
        fixture.file(file, "changed\n");
    }
    send.try_send(WatchEvent::Armed).unwrap();
    cx.run_until_parked();
    let armed = calls.starts();
    // A list asked while one runs starts when that one ends, so the count can still grow here.
    let mut index = 0;
    while index < calls.starts() {
        calls.finish(index);
        cx.run_until_parked();
        index += 1;
    }
    let settled = calls.starts();
    send.try_send(WatchEvent::Wake(WakeKind::ALL)).unwrap();
    cx.run_until_parked();
    assert_eq!(calls.starts(), settled + 1, "a real wake always lists");
    (opened, armed)
}

#[gpui::test]
fn a_seeded_rail_lists_no_drives_again_until_one_changes(cx: &mut TestAppContext) {
    assert_eq!(lists(None, true, cx), (0, 0));
    assert_eq!(lists(Some("events"), true, cx), (0, 1));
    assert_eq!(lists(Some("mounts"), true, cx), (0, 1));
    assert_eq!(lists(None, false, cx).0, 1, "no witness, so the rail lists");
}

#[gpui::test]
fn a_seeded_rail_without_a_watch_still_polls(cx: &mut TestAppContext) {
    let fixture = Fixture::new("rail-witness-unwatched");
    let calls = Rc::new(HeldLists::default());
    let (send, wakes) = async_channel::unbounded();
    let source = cx.new(|_| {
        let mut source = Source::new(calls.clone(), Some("testhost".into()), &Json::Null)
            .with_watch_wakes(wakes);
        source.seed(Seed {
            listing: DRIVES.into(),
            hostname: "testhost".into(),
            witness: fixture.witness(),
        });
        source
    });
    source.update(cx, |source, cx| source.set_polling(true, cx));
    drop(send);
    cx.run_until_parked();
    assert_eq!(calls.starts(), 0);
    cx.executor()
        .advance_clock(Duration::from_millis(POLL_MS + 1));
    cx.run_until_parked();
    assert_eq!(calls.starts(), 1);
}
