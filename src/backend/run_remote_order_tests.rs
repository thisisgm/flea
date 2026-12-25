// Order and quit while a write on a server is out: what waits for it, what passes it, and what still runs.
use super::*;
use crate::backend::permissions::{inspect_standalone, work::inspect_with};

struct Held {
    h: Loop,
    remote: PathBuf,
    local: PathBuf,
    release: std::sync::mpsc::Sender<()>,
    _body: crate::backend::iomount::BodyGuard,
}

// `held` is being made on the server, and nothing about it has been answered.
fn held(tag: &str) -> Held {
    let mut h = Loop::new(tag);
    let (remote, local) = (h.dir.dir("remote"), h.dir.dir("local"));
    h.dir.dir("other");
    h.dir.file("remote/row.txt", "row");
    let body = mountinfo_for(&[&remote, &h.dir.join("other")]);
    let _body = crate::backend::iomount::test_hold_body(body);
    let release = hold_mkdir(&mut h, &remote, "held", EVENT_DEADLINE * 3);
    Held {
        h,
        remote,
        local,
        release,
        _body,
    }
}

fn made(parent: &Path, name: &str) -> String {
    format!(
        r#"{{"c":"mkdir","path":"{}","name":"{name}"}}"#,
        parent.display()
    )
}

fn modes(paths: &[&Path], mode: &str) -> String {
    let named: Vec<String> = paths
        .iter()
        .map(|path| format!("\"{}\"", path.display()))
        .collect();
    let modes = vec![format!("\"{mode}\""); paths.len()].join(",");
    format!(
        r#"{{"c":"permissionsBatch","id":5,"paths":[{}],"modes":[{modes}]}}"#,
        named.join(",")
    )
}

fn mode_of(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

impl Held {
    fn silent(&mut self, line: &str) {
        assert!(self.h.request(line) == Control::Continue);
        let said = self.h.said();
        assert!(said.is_empty(), "{line} must wait: {said}");
    }

    fn answers(&mut self, line: &str, wanted: &str) {
        assert!(self.h.request(line) == Control::Continue);
        let said = self.h.said();
        assert!(said.contains(wanted), "{line} must not wait: {said}");
    }

    fn land(&mut self) -> Control {
        self.release.send(()).unwrap();
        let msg = self
            .h
            ._ops
            .recv_timeout(EVENT_DEADLINE)
            .expect("the held write lands");
        self.h.feed(Event::Op(msg))
    }

    fn drained(&mut self) -> String {
        let h = &mut self.h;
        let (tx, rx) = crate::backend::events::channel::<Event>();
        while !h.ops.pending.is_empty() || h.ops.undo.inspecting() {
            tx.send(Event::Op(
                h._ops.recv_timeout(EVENT_DEADLINE).expect("worker reports"),
            ))
            .unwrap();
            drain(
                &mut h.out,
                &mut h.st,
                &mut h.ops,
                &mut h.flash,
                &rx,
                &h.pool,
                &h.cache,
            );
        }
        h.said()
    }
}

#[test]
fn undo_takes_back_the_last_write_asked_whichever_server_answers_last() {
    let mut s = held("remote-order-undo");
    let (local, other) = (s.local.clone(), s.h.dir.join("other"));
    s.answers(&made(&local, "second"), r#""t":"made","ok":true"#);
    s.h.request(&made(&other, "third"));
    drain_op(&mut s.h);
    assert!(s.h.said().contains("third"), "another server does not wait");
    s.silent(r#"{"c":"undo"}"#);
    assert!(s.land() == Control::Continue);
    assert!(s.h.said().contains("held") && s.h.ops.undo.running());
    let made = [
        s.remote.join("held"),
        local.join("second"),
        other.join("third"),
    ];
    for left in [2, 1, 0] {
        while s.h.ops.undo.running() {
            drain_op(&mut s.h);
        }
        let there: Vec<bool> = made.iter().map(|path| path.is_dir()).collect();
        assert_eq!(
            there,
            [left > 0, left > 1, false],
            "the newest request is undone first"
        );
        s.h.request(r#"{"c":"undo"}"#);
    }
}

#[test]
fn a_redo_and_a_write_behind_it_keep_their_places_after_a_remote_write() {
    let mut s = held("remote-order-redo");
    let local = s.local.clone();
    s.silent(r#"{"c":"redo"}"#);
    s.silent(&made(&local, "after"));
    assert!(
        !local.join("after").exists(),
        "a redo may change any file, so what follows it waits"
    );
    assert!(s.land() == Control::Continue);
    let mut said = s.h.said();
    while !local.join("after").is_dir() {
        drain_op(&mut s.h);
        said.push_str(&s.h.said());
    }
    let at = |text: &str| {
        said.find(text)
            .unwrap_or_else(|| panic!("no {text} in {said}"))
    };
    assert!(
        at("held") < at(r#""where":"redo""#) && at(r#""where":"redo""#) < at("/after"),
        "{said}"
    );
}

#[test]
fn a_local_write_waits_only_for_a_waiting_write_that_names_its_file() {
    let mut s = held("remote-order-shared");
    let (row, local) = (s.remote.join("row.txt"), s.local.clone());
    let both = s.h.dir.file("local/both.txt", "b");
    let free = s.h.dir.file("local/free.txt", "f");
    s.silent(&modes(&[&row, &both], "640"));
    s.silent(&modes(&[&both], "600"));
    s.answers(&modes(&[&free], "600"), r#""ok":true"#);
    s.answers(&made(&local, "beside"), r#""ok":true"#);
    s.answers(&list(&local), r#""t":"listed""#);
    assert!(s.land() == Control::Continue);
    settle(&mut s.h);
    assert_eq!(
        (mode_of(&row), mode_of(&both)),
        (0o640, 0o600),
        "the later mode of the shared file stands"
    );
    assert_eq!(
        s.h.said()
            .matches(r#""t":"permissions","id":5,"op":"applyMany","ok":true"#)
            .count(),
        2
    );
}

#[test]
fn a_list_of_the_touched_folder_waits_and_views_of_the_shown_one_do_not() {
    let mut s = held("remote-order-list");
    let (remote, local) = (s.remote.clone(), s.local.clone());
    s.h.dir.file("local/a.txt", "a");
    s.answers(&list(&local), "a.txt");
    s.answers(
        r#"{"c":"sort","by":"name","desc":true,"first":10}"#,
        r#""t":"#,
    );
    s.answers(r#"{"c":"window","start":0,"count":10}"#, "a.txt");
    s.silent(&list(&remote));
    s.silent(r#"{"c":"window","start":0,"count":9}"#);
    assert!(s.land() == Control::Continue);
    let mut said = s.h.said();
    let shows = |said: &str| {
        said.lines()
            .filter(|l| l.contains(r#""t":"rows""#) && l.contains("held"))
            .count()
    };
    while shows(&said) < 2 {
        let event =
            s.h.rx
                .recv_timeout(EVENT_DEADLINE)
                .expect("the list and its window answer");
        s.h.feed(event);
        said.push_str(&s.h.said());
    }
    assert!(
        said.find(r#""t":"made""#) < said.find(r#""t":"listed""#),
        "{said}"
    );
}

#[test]
fn a_view_never_renumbers_rows_a_waiting_write_names() {
    let mut s = held("remote-order-rows");
    let (remote, local) = (s.remote.clone(), s.local.clone());
    s.h.st.base = remote.clone();
    s.h.st.listing.push("row.txt", false);
    s.silent(r#"{"c":"settags","rows":[0],"op":"add","tag":"Red"}"#);
    s.silent(&list(&local));
    assert_eq!(
        s.h.st.base, remote,
        "the rows still mean the folder they were read from"
    );
    assert!(s.land() == Control::Continue);
    settle(&mut s.h);
    let said = s.h.said();
    assert!(
        said.contains(r#""t":"settagged","ok":1"#) && said.contains(r#""t":"listed""#),
        "{said}"
    );
    assert_eq!(s.h.st.base, local);
}

#[test]
fn quit_and_end_of_input_finish_the_write_that_is_out() {
    for quit in [true, false] {
        let mut s = held("remote-order-leave");
        let end = if quit {
            Event::Request(r#"{"c":"quit"}"#.into())
        } else {
            Event::Closed
        };
        assert!(s.h.feed(end) == Control::Quit && s.h.ops.pending.len() == 1);
        s.release.send(()).unwrap();
        let said = s.drained();
        assert!(said.contains(r#""t":"made","ok":true"#), "{said}");
        assert!(s.remote.join("held").is_dir() && s.h.ops.journal.len() == 1);
    }
}

#[test]
fn a_waiting_write_runs_past_a_hung_scan_before_quit() {
    let mut s = held("remote-order-hung");
    let (remote, other) = (s.remote.clone(), s.h.dir.join("other"));
    let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
    let hold = scanhold::hold(&text(&other), Stage::Read);
    s.silent(&list(&other));
    hold.entered
        .recv_timeout(EVENT_DEADLINE)
        .expect("the other server's scan is out");
    s.silent(&made(&remote, "queued"));
    assert!(s.h.request(r#"{"c":"quit"}"#) == Control::Continue);
    let gave_up = s.h.wait(|event| matches!(event, Event::QuitScan));
    assert!(
        s.h.feed(gave_up) == Control::Continue,
        "an accepted write still waits"
    );
    assert!(
        s.land() == Control::Quit,
        "the queued write is out, so the drain finishes it"
    );
    let said = s.drained();
    assert!(
        said.contains("queued") && remote.join("queued").is_dir() && !hold.over(),
        "{said}"
    );
    hold.release();
}

#[test]
fn an_inspection_out_at_quit_still_answers_and_its_close_waits_for_it() {
    for close_first in [true, false] {
        let mut s = held("remote-order-inspect");
        assert!(s.land() == Control::Continue);
        let _ = s.h.said();
        let row = s.remote.join("row.txt");
        let (release, held) = channel::<()>();
        let work = move |id: usize, path: &Path| {
            let _ = held.recv_timeout(EVENT_DEADLINE);
            inspect_standalone(id, path)
        };
        inspect_with(&mut s.h.out, &mut s.h.ops, 8, row, EVENT_DEADLINE, work);
        s.answers(&made(&s.local.clone(), "beside"), r#""ok":true"#);
        if close_first {
            s.silent(r#"{"c":"permissions","op":"close","id":8}"#);
        }
        assert!(
            s.h.request(r#"{"c":"quit"}"#) == Control::Quit,
            "the drain waits for the inspection and answers its close"
        );
        release.send(()).unwrap();
        let said = s.drained();
        let inspected = said
            .find(r#""op":"inspect","ok":true"#)
            .expect("the inspection answers");
        assert!(
            !close_first || said.find(r#""op":"close","ok":true"#) > Some(inspected),
            "{said}"
        );
    }
}

#[path = "run_remote_menu_tests.rs"]
mod menu_tests;

#[path = "run_remote_inspect_tests.rs"]
mod inspect_tests;
