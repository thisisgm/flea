// Round-7 regressions: a write accepted before quit or end of input always runs, whichever gate or undo it waited behind.
use super::r2_tests::route_with_search;
use super::*;

struct Held {
    h: Loop,
    touched: PathBuf,
    kept: PathBuf,
    release: std::sync::mpsc::Sender<()>,
    _body: crate::backend::iomount::BodyGuard,
}

fn made(parent: &Path, name: &str) -> String {
    format!(r#"{{"c":"mkdir","path":"{}","name":"{name}"}}"#, parent.display())
}

fn quit_scan(event: &Event) -> bool {
    matches!(event, Event::QuitScan)
}

// `first` and `second` were made in the remote folder `touched`, and the undo of `second` is out and held.
fn held_undo(tag: &str) -> Held {
    let mut h = Loop::new(tag);
    let (touched, local) = (h.dir.dir("touched"), h.dir.dir("local"));
    h.dir.dir("remote");
    h.dir.file("touched/row.txt", "row");
    let body = format!(
        "{}31 1 0:46 / {} rw - nfs n:/t rw\n",
        remote_body(&touched),
        h.dir.join("remote").display()
    );
    let _body = crate::backend::iomount::test_hold_body(body);
    h.request(&made(&touched, "first"));
    h.request(&made(&touched, "second"));
    super::remote_queue_tests::settle(&mut h);
    let _ = h.said();
    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");
    Held { h, touched, kept: local.join("kept"), release, _body }
}

impl Held {
    fn write(&mut self) {
        let line = made(self.kept.parent().unwrap(), "kept");
        assert!(self.h.request(&line) == Control::Continue);
    }

    fn undone(&mut self) -> Control {
        let done = self.h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
        assert!(matches!(done, OpMsg::UndoDone { .. }));
        self.h.feed(Event::Op(done))
    }
}

#[test]
fn a_path_write_sent_during_an_undo_and_a_hung_remote_scan_survives_quit() {
    for undo_lands_first in [true, false] {
        let mut s = held_undo("undo-r7-ingress");
        let remote = s.h.dir.join("remote");
        let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
        let hold = scanhold::hold(&text(&remote), Stage::Read);
        s.h.request(&list(&remote));
        hold.entered.recv_timeout(EVENT_DEADLINE).expect("unrelated remote scan entered");
        s.write();
        assert!(!s.kept.exists(), "the write waits for the undo");

        assert!(s.h.request(r#"{"c":"quit"}"#) == Control::Continue);
        if undo_lands_first {
            s.release.send(()).unwrap();
            assert!(s.undone() == Control::Continue);
            assert!(s.kept.is_dir(), "the write runs once the undo lands, past the hung scan");
            let gave_up = s.h.wait(quit_scan);
            assert!(s.h.feed(gave_up) == Control::Quit);
        } else {
            let gave_up = s.h.wait(quit_scan);
            assert!(s.h.feed(gave_up) == Control::Continue, "the undo and its write still wait");
            s.release.send(()).unwrap();
            assert!(s.undone() == Control::Quit);
        }
        assert!(s.kept.is_dir() && !hold.over(), "undo lands first: {undo_lands_first}");
        hold.release();
    }
}

#[test]
fn a_path_write_passes_a_hung_scan_the_replay_started_and_quit_keeps_its_grace() {
    for quit_first in [true, false] {
        let mut s = held_undo("undo-r7-replay");
        let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
        let hold = scanhold::hold(&text(&s.touched), Stage::Read);
        s.h.request(&list(&s.touched));
        s.write();
        if quit_first {
            assert!(s.h.request(r#"{"c":"quit"}"#) == Control::Continue);
        }
        s.release.send(()).unwrap();
        assert!(s.undone() == Control::Continue);
        hold.entered.recv_timeout(EVENT_DEADLINE).expect("the replayed list scans");
        assert!(s.kept.is_dir(), "the write passes the scan, quit first: {quit_first}");
        if !quit_first {
            assert!(s.h.request(r#"{"c":"quit"}"#) == Control::Continue);
        }
        // Without the grace a quit the undo kept would wait for this scan until the window kills the backend.
        let gave_up = s.h.wait(quit_scan);
        assert!(s.h.feed(gave_up) == Control::Quit && !hold.over());
        hold.release();
    }
}

#[test]
fn a_write_behind_a_second_undo_runs_after_quit_or_end_of_input() {
    // The row request keeps the second undo in the listing gate, so it starts only when the scan lands.
    for scan_lands_first in [true, false] {
        for quit in [true, false] {
            let case = format!("scan lands first {scan_lands_first}, quit {quit}");
            let mut s = held_undo("undo-r7-second");
            let _grace = listwork::limit::test_hold_quit_wait(EVENT_DEADLINE);
            let hold = scanhold::hold(&text(&s.touched), Stage::Read);
            s.h.request(&list(&s.touched));
            if scan_lands_first {
                s.h.request(r#"{"c":"menuaction","op":"snapshot","id":9,"rows":[0]}"#);
            }
            s.h.request(r#"{"c":"undo"}"#);
            s.write();
            let end = if quit { Event::Request(r#"{"c":"quit"}"#.into()) } else { Event::Closed };
            assert!(s.h.feed(end) == Control::Continue, "{case}");

            s.release.send(()).unwrap();
            assert!(s.undone() == Control::Continue, "{case}");
            hold.entered.recv_timeout(EVENT_DEADLINE).expect("the replayed list scans");
            assert!(s.h.ops.undo.running() != scan_lands_first, "{case}");
            hold.release();
            let landed = s.h.wait(is_list);
            assert!(s.h.feed(landed) == Control::Continue, "{case}");
            assert!(s.h.ops.undo.running(), "the second undo is out, {case}");
            let mut control = Control::Continue;
            while s.h.ops.undo.running() {
                let done = s.h._ops.recv_timeout(EVENT_DEADLINE).expect("second undo done");
                control = s.h.feed(Event::Op(done));
            }
            assert!(control == Control::Quit, "{case}");
            assert!(!s.touched.join("first").exists() && s.kept.is_dir(), "{case}");
        }
    }
}

// The search gate hands waiting lines back as requests, so a request the loop sees after quit may have been accepted before it.
#[test]
fn a_write_the_search_gate_hands_back_after_quit_still_runs() {
    let mut s = held_undo("undo-r7-search");
    let root = text(&s.touched);
    s.h.st.search_session = Some(Session::open_sync(&root, &root, false));
    let (mut jobs, mut buffered) = (crate::backend::searchjobs::Gate::default(), VecDeque::new());
    let write = made(s.kept.parent().unwrap(), "kept");
    for line in [r#"{"c":"searchquery","query":"row","gen":2,"count":9}"#, r#"{"c":"undo"}"#, &write, r#"{"c":"quit"}"#] {
        let event = Event::Request(line.to_string());
        assert!(route_with_search(&mut s.h, &mut jobs, &mut buffered, event) == Control::Continue, "{line}");
    }
    s.release.send(()).unwrap();
    let until = Instant::now() + EVENT_DEADLINE;
    let mut control = Control::Continue;
    while control == Control::Continue {
        assert!(Instant::now() < until, "the loop never left");
        let next = buffered.pop_front().or_else(|| s.h._ops.try_recv().ok().map(Event::Op));
        if let Some(event) = next.or_else(|| s.h.rx.recv_timeout(Duration::from_millis(10)).ok()) {
            control = route_with_search(&mut s.h, &mut jobs, &mut buffered, event);
        }
    }
    assert!(!s.touched.join("first").exists(), "the second undo ran");
    assert!(s.kept.is_dir(), "the write behind it ran before quit");
}

// A scan that starts after a quit was accepted has the grace, and a write accepted before that quit still passes it.
#[test]
fn a_scan_started_after_quit_has_the_grace_and_holds_no_earlier_write() {
    let mut s = held_undo("undo-r7-grace");
    s.release.send(()).unwrap();
    assert!(s.undone() == Control::Continue);
    let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
    let hold = scanhold::hold(&text(&s.touched), Stage::Read);
    s.h.gate.leave();
    s.h.request(&list(&s.touched));
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("scan entered");
    s.write();
    assert!(s.kept.is_dir());
    assert!(s.h.request(r#"{"c":"quit"}"#) == Control::Continue);
    assert!(!s.h.gate.can_bypass(&made(&s.touched, "late")), "nothing passes a quit that waits");
    let gave_up = s.h.wait(quit_scan);
    assert!(s.h.feed(gave_up) == Control::Quit);
    hold.release();
}

#[test]
fn a_fuzzy_jump_answers_while_a_write_waits_for_an_undo() {
    let mut s = held_undo("undo-r7-fuzzy");
    let local = s.kept.parent().unwrap().to_path_buf();
    s.h.dir.file("local/alpine.txt", "a");
    s.h.request(&list(&local));
    s.write();
    let _ = s.h.said();
    s.h.request(r#"{"c":"fuzzyjump","query":"alp","id":4}"#);
    let said = s.h.said();
    assert!(said.contains(r#""t":"fuzzyjumped""#) && !s.kept.exists(), "{said}");
    s.h.request(&list(&local));
    assert!(s.h.said().contains("alpine.txt"), "browsing goes on, so the jump did not wait");
    s.release.send(()).unwrap();
    assert!(s.undone() == Control::Continue && s.kept.is_dir());
}
