// Permissions on many files of one server: one worker at a time, and closing early costs the loop nothing.
use super::*;
use crate::backend::opsdispatch::report_op;
use std::sync::mpsc::{Receiver, Sender};

const FILES: usize = 40;

struct Dialog {
    s: Held,
    row: PathBuf,
    entered: Receiver<usize>,
    release: Sender<()>,
}

// Permissions open on `FILES` rows of the server, ids from 100, each read held until `release` speaks.
fn opened(tag: &str) -> Dialog {
    let mut s = held(tag);
    assert!(s.land() == Control::Continue);
    let _ = s.h.said();
    let row = s.remote.join("row.txt");
    let (entered_tx, entered) = channel();
    let (release, held) = channel::<()>();
    let held = std::sync::Arc::new(std::sync::Mutex::new(held));
    for id in 100..100 + FILES {
        let (entered_tx, held) = (entered_tx.clone(), std::sync::Arc::clone(&held));
        let work = move |id: usize, path: &Path| {
            let _ = entered_tx.send(id);
            let _ = held.lock().unwrap().recv_timeout(EVENT_DEADLINE);
            inspect_standalone(id, path)
        };
        let path = row.clone();
        inspect_with(&mut s.h.out, &mut s.h.ops, id, path, EVENT_DEADLINE, work);
    }
    assert!(s.h.said().is_empty(), "nothing is read on the loop");
    Dialog {
        s,
        row,
        entered,
        release,
    }
}

impl Dialog {
    // Lands one inspection without the loop's replay, so a test sees whether it would ask the queue again.
    fn land_one(&mut self) -> String {
        self.release.send(()).unwrap();
        let h = &mut self.s.h;
        let msg = h._ops.recv_timeout(EVENT_DEADLINE).expect("inspected");
        report_op(&mut h.out, &mut h.ops, msg);
        h.said()
    }
}

fn closing(id: usize) -> String {
    format!(r#"{{"c":"permissions","op":"close","id":{id}}}"#)
}

#[test]
fn many_files_on_one_server_are_inspected_one_at_a_time_in_order() {
    let mut d = opened("remote-inspect-many");
    for id in 100..100 + FILES {
        assert_eq!(d.entered.recv_timeout(EVENT_DEADLINE), Ok(id));
        if id == 100 {
            let second = d.entered.recv_timeout(Duration::from_millis(300));
            assert!(second.is_err(), "one server gets one worker: {second:?}");
            let other = d.s.h.dir.file("other/there.txt", "o");
            d.s.h.request(&format!(
                r#"{{"c":"permissions","op":"inspect","id":9,"path":"{}"}}"#,
                other.display()
            ));
            drain_op(&mut d.s.h);
            let said = d.s.h.said();
            assert!(
                said.contains(r#""id":9,"op":"inspect","ok":true"#),
                "{said}"
            );
        }
        let said = d.land_one();
        let wanted = format!(r#""id":{id},"op":"inspect","ok":true"#);
        assert!(said.contains(&wanted), "{said}");
    }
    assert!(!d.s.h.ops.undo.inspecting());
}

#[test]
fn closing_on_many_files_queues_nothing_and_answers_every_request_once() {
    let mut d = opened("remote-inspect-escape");
    assert_eq!(d.entered.recv_timeout(EVENT_DEADLINE), Ok(100));
    for id in 100..100 + FILES {
        assert!(d.s.h.request(&closing(id)) == Control::Continue);
    }
    assert!(!d.s.h.ops.undo.waiting(), "no close waits in the queue");
    let mut said = d.s.h.said();
    assert!(
        !said.contains(r#""id":100,"#),
        "the one out answers first: {said}"
    );
    said.push_str(&d.land_one());
    assert!(!d.s.h.ops.undo.inspecting(), "the rest were never started");
    assert!(d.entered.recv_timeout(Duration::from_millis(50)).is_err());
    for id in 100..100 + FILES {
        let at = |op: &str| {
            let wanted = format!(r#""id":{id},"op":"{op}""#);
            assert_eq!(said.matches(&wanted).count(), 1, "{wanted} in {said}");
            said.find(&wanted)
        };
        assert!(at("inspect") < at("close"), "{said}");
    }
    assert_eq!(d.s.h.ops.permissions.held_path(100 + FILES - 1), None);
    let again = format!(
        r#"{{"c":"permissions","op":"inspect","id":300,"path":"{}"}}"#,
        d.row.display()
    );
    d.s.silent(&again);
    drain_op(&mut d.s.h);
    assert!(d
        .s
        .h
        .said()
        .contains(r#""id":300,"op":"inspect","ok":true"#));
}

#[test]
fn an_inspection_that_lands_asks_only_its_own_dialogs_requests_again() {
    let mut d = opened("remote-inspect-replay");
    let remote = d.s.remote.clone();
    let release = hold_mkdir(&mut d.s.h, &remote, "second", EVENT_DEADLINE * 3);
    d.s.silent(&made(&remote, "third"));
    let _ = d.land_one();
    assert!(
        !d.s.h.ops.undo.take_freed(),
        "a write that waits for a write is not asked again for an inspection"
    );
    d.s.silent(r#"{"c":"permissions","op":"apply","id":101,"mode":"600"}"#);
    d.s.silent(&closing(101));
    let _ = d.land_one();
    assert!(d.s.h.ops.undo.take_freed(), "its own dialog's requests are");
    release.send(()).unwrap();
}
