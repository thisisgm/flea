use std::cell::{Cell, RefCell};

use super::*;
use crate::radio::native_brcm::left_on;
use crate::radio::sys::System;

#[test]
fn one_owner_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let run = RunDir::new(dir.path());
    let mut first = Journal::open(&run).unwrap();
    first
        .record(Step::Regdom {
            alpha2: "DE".into(),
        })
        .unwrap();
    let e = Journal::open(&run).err().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
    drop(first);
    // The next owner finds what the last one left.
    let second = Journal::open(&run).unwrap();
    assert_eq!(
        second.steps(),
        [Step::Regdom {
            alpha2: "DE".into()
        }]
    );
}

#[test]
fn steps_read_as_they_were_written() {
    let step = Step::Station {
        station: "wlan0".into(),
        connection: Some("8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10".into()),
    };
    let json = serde_json::to_string(&step).unwrap();
    assert_eq!(
        json,
        r#"{"step":"station","station":"wlan0","connection":"8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10"}"#
    );
    assert_eq!(serde_json::from_str::<Step>(&json).unwrap(), step);
    assert!(is_uuid("8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10"));
    assert!(!is_uuid("--"));
}

/// A native interface, and what undoing did to it.
struct Radio {
    index: Cell<Option<u32>>,
    /// What turning AWDL off fails with.
    stuck: Cell<Option<i32>>,
    /// And what it fails with the first time, where that's something else.
    first: Cell<Option<i32>>,
    calls: RefCell<Vec<&'static str>>,
}

impl Radio {
    fn new(index: u32, stuck: Option<i32>) -> Self {
        Radio {
            index: Cell::new(Some(index)),
            stuck: Cell::new(stuck),
            first: Cell::default(),
            calls: RefCell::default(),
        }
    }
}

impl Native for Radio {
    fn index(&self) -> Option<u32> {
        self.index.get()
    }

    fn set_flags(&self, _: u32, _: u32) -> io::Result<()> {
        self.calls.borrow_mut().push("flags");
        Ok(())
    }

    fn stop(&self, _: u32) -> io::Result<()> {
        self.calls.borrow_mut().push("stop");
        let code = self.first.take().or(self.stuck.get());
        code.map_or(Ok(()), |code| Err(io::Error::from_raw_os_error(code)))
    }

    fn destroy(&self, _: &str) -> io::Result<()> {
        self.calls.borrow_mut().push("destroy");
        self.index.set(None);
        Ok(())
    }
}

const ON: Step = Step::NativeAwdl { index: 9 };
const FLAGS: Step = Step::NativeFlags { index: 9, flags: 0 };

fn made(index: Option<u32>) -> Step {
    Step::NativeInterface {
        station: "wlan0".into(),
        index,
    }
}

/// Undoes `steps`, and returns what that did and what a later start finds.
fn undone(radio: &Radio, steps: &[Step]) -> (Vec<&'static str>, Vec<Step>) {
    let dir = tempfile::tempdir().unwrap();
    let run = RunDir::new(dir.path());
    let mut journal = Journal::open(&run).unwrap();
    for step in steps {
        journal.record(step.clone()).unwrap();
    }
    journal.undo_with(&System, radio).unwrap();
    drop(journal);
    let left = Journal::open(&run).unwrap();
    assert_eq!(run.file(FILE).exists(), !left.is_empty());
    (radio.calls.take(), left.steps().to_vec())
}

#[test]
fn awdl_that_will_not_go_off_stays_recorded_and_holds_nothing_else_up() {
    for code in [libc::EIO, libc::EBADE, libc::ENOMEM] {
        let radio = Radio::new(9, Some(code));
        let (did, mut left) = undone(&radio, &[FLAGS, ON]);
        assert_eq!((&did[..], &left[..]), (&["stop", "flags"][..], &[ON][..]));
        // Sessions that find it on, or turn it on again, never add up.
        for _ in 0..3 {
            left.extend([FLAGS, ON]);
            (_, left) = undone(&radio, &left);
            assert_eq!(left, [ON]);
        }
        radio.stuck.set(None);
        assert_eq!(undone(&radio, &left), (vec!["stop"], vec![]));
    }
}

#[test]
fn awdl_is_settled_once_it_is_off_or_its_interface_is_gone() {
    let off = Radio::new(9, None);
    assert_eq!(undone(&off, &[ON]), (vec!["stop"], vec![]));
    let going = Radio::new(9, Some(libc::ENODEV));
    assert_eq!(undone(&going, &[ON]), (vec!["stop"], vec![]));
    let another = Radio::new(10, Some(libc::EIO));
    assert_eq!(undone(&another, &[ON]), (vec![], vec![]));
    // Deleting its interface settles it at the next try.
    let radio = Radio::new(9, Some(libc::EIO));
    let (did, left) = undone(&radio, &[made(Some(9)), FLAGS, ON]);
    assert_eq!(
        (did, &left[..]),
        (vec!["stop", "flags", "destroy"], &[ON][..])
    );
    assert_eq!(undone(&radio, &left), (vec![], vec![]));
}

#[test]
fn only_the_interface_made_here_is_deleted() {
    let radio = Radio::new(9, None);
    assert_eq!(undone(&radio, &[made(Some(9))]), (vec!["destroy"], vec![]));
    let another = Radio::new(10, None);
    let steps = [made(Some(9)), FLAGS, ON];
    assert_eq!(undone(&another, &steps), (vec![], vec![]));
}

#[test]
fn an_interface_that_was_never_seen_here_is_left_alone() {
    // Making it failed, or the session ended there, and another came since.
    for index in [9, 10] {
        let radio = Radio::new(index, None);
        assert_eq!(undone(&radio, &[made(None)]), (vec![], vec![]));
        assert_eq!(radio.index.get(), Some(index));
    }
}

#[test]
fn an_interface_step_from_before_it_had_an_index_still_reads_and_deletes_nothing() {
    let json = r#"[{"step":"native-interface","station":"wlan0"}]"#;
    let dir = tempfile::tempdir().unwrap();
    let run = RunDir::new(dir.path());
    std::fs::write(run.file(FILE), json).unwrap();
    let mut journal = Journal::open(&run).unwrap();
    assert_eq!(journal.steps(), [made(None)]);
    let radio = Radio::new(10, None);
    journal.undo_with(&System, &radio).unwrap();
    assert!(radio.calls.take().is_empty() && journal.is_empty());
}

#[test]
fn awdl_that_went_off_at_any_try_is_recorded_no_more() {
    for stuck in [None, Some(libc::ENODEV)] {
        let dir = tempfile::tempdir().unwrap();
        let run = RunDir::new(dir.path());
        let mut journal = Journal::open(&run).unwrap();
        for step in [ON, FLAGS, ON] {
            journal.record(step).unwrap();
        }
        let radio = Radio::new(9, stuck);
        radio.first.set(Some(libc::EIO));
        journal.undo_with(&System, &radio).unwrap();
        assert_eq!(radio.calls.take(), ["stop", "flags", "stop"]);
        drop(journal);
        assert!(Journal::open(&run).unwrap().is_empty());
        // So what somebody else turns on there next is theirs.
        assert!(!left_on(&run, 9));
        // Once it's off, it isn't turned off again.
        let steps = [ON, FLAGS, ON, ON];
        assert_eq!(undone(&radio, &steps), (vec!["stop", "flags"], vec![]));
    }
}
