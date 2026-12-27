// Round-3 regressions: what waits behind an undo keeps its order, and a newer view replaces the views that wait.
use super::r2_tests::route_with_search;
use super::*;
use crate::backend::contents::{Done as ContentsDone, Outcome, Snapshot};

struct Held {
    h: Loop,
    jobs: crate::backend::searchjobs::Gate,
    buffered: VecDeque<Event>,
    touched: PathBuf,
    other: PathBuf,
    release: std::sync::mpsc::Sender<()>,
}

// An undo of a new folder in `touched` is out and held, with whatever `before` asked already answered.
fn held_undo(tag: &str, before: impl FnOnce(&mut Loop, &Path, &Path)) -> Held {
    let mut h = Loop::new(tag);
    let (touched, other) = (h.dir.dir("touched"), h.dir.dir("other"));
    h.dir.file("touched/alpha.txt", "needle");
    h.dir.file("other/alpine.txt", "needle");
    mkdir(&mut h, &touched, "gone");
    before(&mut h, &touched, &other);
    let _ = h.said();
    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");
    let jobs = crate::backend::searchjobs::Gate::default();
    Held { h, jobs, buffered: VecDeque::new(), touched, other, release }
}

fn mkdir(h: &mut Loop, parent: &Path, name: &str) {
    h.request(&format!(r#"{{"c":"mkdir","path":"{}","name":"{name}"}}"#, parent.display()));
}

fn search_open(path: &Path) -> String {
    format!(r#"{{"c":"searchopen","path":"{0}","folder":"{0}","hidden":false}}"#, path.display())
}

fn query(text: &str, r#gen: usize) -> String {
    format!(r#"{{"c":"searchquery","query":"{text}","gen":{},"count":10}}"#, r#gen)
}

pub(super) fn contents(path: &Path, r#gen: usize) -> String {
    format!(r#"{{"c":"searchcontents","path":"{}","query":"needle","gen":{},"count":10}}"#, path.display(), r#gen)
}

// Waits for the contents search out over `hits` and answers it with one known match, `not-mine.txt`: the box may have
// no ripgrep sandbox, so only the worker's own ticket is used.
pub(super) fn known_match(h: &Loop, hits: &Path) -> Event {
    let Event::Contents(real) = h.wait(|event| matches!(event, Event::Contents(_))) else {
        unreachable!()
    };
    let snapshot = Snapshot {
        ask: crate::backend::contents::Ask::parse(&contents(hits, 1)).unwrap(),
        matches: vec![flea::ui_logic_file_search::ContentsMatch {
            row: 0,
            path: "not-mine.txt".into(),
            path_bytes: b"not-mine.txt".to_vec(),
            line_no: 1,
            line: "needle".into(),
            operable: true,
        }],
        rule_hidden: Default::default(),
        scanned: 1,
        dev: 0,
        root_inode: None,
        writable: true,
        ms: 0.0,
        partial: false,
    };
    Event::Contents(ContentsDone { result: Outcome::Ready(snapshot), ..real })
}

impl Held {
    fn event(&mut self, event: Event) {
        assert!(route_with_search(&mut self.h, &mut self.jobs, &mut self.buffered, event) == Control::Continue);
    }

    fn send(&mut self, line: &str) {
        self.event(Event::Request(line.to_string()));
    }

    // Lets the undo land, then feeds the loop until `done` holds for everything it has said.
    fn land_until(&mut self, done: impl Fn(&str) -> bool) -> String {
        self.release.send(()).expect("the undo worker waits for its release");
        let landed = self.h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
        assert!(matches!(landed, OpMsg::UndoDone { .. }), "nothing answers before the undo");
        self.event(Event::Op(landed));
        let mut said = self.h.said();
        let until = Instant::now() + EVENT_DEADLINE;
        while !done(&said) || self.jobs.busy() || !self.buffered.is_empty() {
            assert!(Instant::now() < until, "the loop never settled: {said}");
            let next = self.buffered.pop_front();
            let next = next.or_else(|| self.h._ops.try_recv().ok().map(Event::Op));
            if let Some(event) = next.or_else(|| self.h.rx.recv_timeout(Duration::from_millis(10)).ok()) {
                self.event(event);
            }
            said.push_str(&self.h.said());
        }
        said
    }
}

fn answered(r#gen: usize) -> impl Fn(&str) -> bool {
    move |said| {
        said.lines().any(|line| {
            field_str(line, "t").as_deref() == Some("searched")
                && crate::json::field_usize(line, "gen") == Some(r#gen)
                && !crate::json::field_bool(line, "walking")
        })
    }
}

#[test]
fn a_query_sent_behind_a_waiting_searchopen_is_answered_from_that_search() {
    for older_session in [false, true] {
        let mut held = held_undo("undo-r3-open-query", |h, _, other| {
            if older_session {
                h.request(&search_open(other));
                let landed = h.landing();
                h.feed(landed);
            }
        });
        let touched = held.touched.clone();
        held.send(&search_open(&touched));
        held.send(&query("alp", 2));
        assert!(held.h.said().is_empty(), "both wait for the undo, older session: {older_session}");
        assert!(!held.jobs.busy(), "the session open now must not answer, older session: {older_session}");
        let said = held.land_until(answered(2));
        let at = |text: &str| said.find(text).unwrap_or_else(|| panic!("no {text}: {said}"));
        assert!(at("undone") < at("searchopened") && at("searchopened") < at("alpha.txt"), "{said}");
        assert!(!said.contains("alpine.txt"), "the older session answered: {said}");
    }
}

#[test]
fn closing_a_waiting_search_leaves_no_session_open() {
    let mut held = held_undo("undo-r3-open-close", |_, _, _| {});
    let touched = held.touched.clone();
    held.send(&search_open(&touched));
    held.send(r#"{"c":"searchclose"}"#);
    let said = held.land_until(|said| said.contains("searchclosed"));
    assert!(said.find("searchopened") < said.find("searchclosed"), "{said}");
    assert!(held.h.st.search_session.is_none());
}

#[test]
fn a_contents_search_that_lands_during_an_undo_never_renumbers_a_waiting_row_write() {
    let mut held = held_undo("undo-r3-contents", |h, _, _| {
        for folder in ["away", "hits", "dest"] {
            h.dir.dir(folder);
        }
        h.dir.file("away/mine.txt", "mine");
        h.dir.file("hits/not-mine.txt", "needle");
        let away = h.dir.join("away");
        h.request(&list(&away));
    });
    let (hits, dest) = (held.h.dir.join("hits"), held.h.dir.join("dest"));
    held.send(&contents(&hits, 1));
    assert!(held.h.st.contents.busy(), "a search of an unrelated folder starts at once");
    held.send(&format!(r#"{{"c":"transfer","op":"copy","paths":[],"rows":[0],"dest":"{}"}}"#, dest.display()));

    let found = known_match(&held.h, &hits);
    let stamp = held.h.st.generation;
    held.event(found);
    assert_eq!(held.h.st.generation, stamp, "the listing keeps its numbering while the write waits");
    assert!(held.h.said().is_empty(), "no match publishes mid-undo");

    let said = held.land_until(|said| said.contains("transferdone") && said.contains("not-mine.txt"));
    assert!(dest.join("mine.txt").is_file(), "{said}");
    assert!(!dest.join("not-mine.txt").exists(), "the write took the contents match: {said}");
    assert_eq!(held.h.st.base, hits, "the held matches still land after the write");
}

#[test]
fn closing_a_menu_waits_for_the_action_that_menu_queued() {
    let mut held = held_undo("undo-r3-menu", |h, _, other| {
        let item = other.join("alpine.txt");
        h.request(&format!(
            r#"{{"c":"menuaction","op":"snapshot","id":7,"paths":["{0}"],"cursorPath":"{0}"}}"#,
            item.display()
        ));
        let reply = h._ops.recv_timeout(EVENT_DEADLINE).expect("snapshot reply");
        assert!(matches!(&reply, OpMsg::Meta { line } if line.contains(r#""ok":true"#)));
    });
    let other = held.other.clone();
    held.send(&format!(
        r#"{{"c":"rename","path":"{}","to":"renamed.txt","menuId":7}}"#,
        other.join("alpine.txt").display()
    ));
    held.send(r#"{"c":"menuaction","op":"close","id":7}"#);
    held.send(&format!(
        r#"{{"c":"menuaction","op":"snapshot","id":8,"paths":["{}"]}}"#,
        other.display()
    ));
    let said = held.land_until(|said| said.contains(r#""op":"snapshot""#) && said.contains(r#""t":"renamed""#));
    assert!(other.join("renamed.txt").is_file(), "the menu's own action must run: {said}");
    assert!(!said.contains("reopen the menu"), "{said}");
}

#[test]
fn a_newer_folder_replaces_every_view_that_waits() {
    for case in ["searchopen", "search", "listpaths", "searchcontents", "list"] {
        for remote in [false, true] {
            let mut held = held_undo(&format!("undo-r3-stale-{case}-{remote}"), |_, _, _| {});
            let (touched, other) = (held.touched.clone(), held.other.clone());
            let _body = remote.then(|| crate::backend::iomount::test_hold_body(remote_body(&other)));
            match case {
                "searchopen" => {
                    held.send(&search_open(&touched));
                    held.send(&query("alp", 1));
                }
                "search" => held.send(&format!(
                    r#"{{"c":"search","path":"{}","query":"alp","hidden":false}}"#,
                    touched.display()
                )),
                "listpaths" => held.send(&format!(
                    r#"{{"c":"listpaths","paths":["{}"],"first":10}}"#,
                    touched.join("gone").display()
                )),
                "searchcontents" => held.send(&contents(&touched, 1)),
                _ => held.send(&list(&touched)),
            }
            let kept = format!(r#"{{"c":"mkdir","path":"{}","name":"kept"}}"#, touched.display());
            held.send(&kept);
            assert!(held.h.said().is_empty(), "{case} waits for the undo");
            held.send(&list(&other));
            if remote {
                let landed = held.h.wait(is_list);
                held.event(landed);
            }
            let now = held.h.said();
            assert!(now.contains("alpine.txt"), "{case}: the newer folder answers at once: {now}");
            let said = held.land_until(|said| said.contains(r#""t":"made""#));
            assert!(touched.join("kept").is_dir(), "{case}: the write behind the stale view runs");
            assert_eq!(held.h.st.base, other, "{case}: the stale view took the newer folder's place: {said}");
            for stale in ["listed", "searchopened", "searched", "alpha.txt"] {
                assert!(!said.contains(stale), "{case}: {stale} from the stale view: {said}");
            }
            assert!(held.h.st.search.is_none() && held.h.st.search_session.is_none(), "{case}");
            assert!(!held.h.st.contents.busy(), "{case}");
        }
    }
}

#[test]
fn a_newer_search_replaces_a_waiting_search_but_keeps_the_folder_behind_it() {
    let mut held = held_undo("undo-r3-search-order", |_, _, _| {});
    let (touched, other) = (held.touched.clone(), held.other.clone());
    held.send(&search_open(&touched));
    held.send(&query("alp", 1));
    held.send(&search_open(&other));
    assert!(held.h.said().contains("searchopened"), "nothing it depends on waits any more");

    // A list still waiting is the folder the search opens over, so the search keeps its place behind it.
    held.send(&list(&touched));
    held.send(&search_open(&other));
    held.send(&query("alp", 2));
    assert!(held.h.said().is_empty());
    let said = held.land_until(answered(2));
    assert!(said.find("listed") < said.find("searchopened"), "{said}");
    assert!(said.contains("alpine.txt"), "{said}");
}

#[test]
fn a_write_stamped_with_the_shown_listing_holds_a_newer_folder_back() {
    let mut held = held_undo("undo-r3-stamp", |h, _, other| {
        h.request(&list(other));
    });
    let (touched, other) = (held.touched.clone(), held.other.clone());
    let dest = held.h.dir.dir("dest");
    let away = held.h.dir.dir("away");
    held.send(&format!(
        r#"{{"c":"transfer","op":"copy","paths":["{}"],"rows":[],"dest":"{}","listing":{}}}"#,
        other.join("alpine.txt").display(),
        dest.display(),
        held.h.st.generation
    ));
    held.send(&list(&touched));
    held.send(&list(&away));
    assert!(held.h.said().is_empty(), "a new listing would refuse the stamped write");
    assert!(held.h.ops.undo.rows_waiting(), "a walk filling the listing rests meanwhile");
    let said = held.land_until(|said| said.contains("transferdone"));
    assert!(dest.join("alpine.txt").is_file(), "{said}");
    assert_eq!(held.h.st.base, away, "{said}");
    assert!(!held.h.ops.undo.rows_waiting());
}

#[test]
fn a_list_waits_when_a_folder_open_in_place_under_it_is_touched() {
    let mut held = held_undo("undo-r3-expanded", |h, touched, _| {
        let root = h.dir.path().to_path_buf();
        h.request(&list(&root));
        h.st.outline.open.insert(touched.to_path_buf());
    });
    let (root, other) = (held.h.dir.path().to_path_buf(), held.other.clone());
    held.send(&list(&other));
    assert!(held.h.said().contains("alpine.txt"), "a folder that draws no open child answers at once");
    held.send(&list(&root));
    assert!(held.h.said().is_empty(), "the listing would draw rows the undo is removing");
    let said = held.land_until(|said| said.contains(r#""t":"rows""#));
    assert!(said.contains("touched/alpha.txt") && !said.contains("touched/gone"), "{said}");
}

#[test]
fn reads_that_no_waiting_request_can_change_still_answer_during_an_undo() {
    let mut held = held_undo("undo-r3-pass", |h, _, other| {
        h.request(&list(other));
    });
    let touched = held.touched.clone();
    held.send(&format!(r#"{{"c":"mkdir","path":"{}","name":"kept"}}"#, touched.display()));
    held.send(r#"{"c":"window","start":0,"count":10}"#);
    assert!(held.h.said().contains("alpine.txt"), "scrolling goes on while a write waits");
    held.send(r#"{"c":"formats","id":3}"#);
    assert!(held.h.said().contains(r#""id":3"#));
    // Once a new listing waits, a window belongs to that listing.
    held.send(r#"{"c":"sort","by":"size","desc":true}"#);
    held.send(r#"{"c":"window","start":0,"count":10}"#);
    assert!(held.h.said().is_empty());
    let said = held.land_until(|said| said.contains(r#""t":"rows""#));
    let at = |text: &str| said.find(text).unwrap_or_else(|| panic!("no {text}: {said}"));
    assert!(at(r#""t":"made""#) < at(r#""t":"listed""#) && at(r#""t":"listed""#) < at(r#""t":"rows""#), "{said}");
}

// Every sort and window is answered once, because the window counts the replies; see Gate::let_go_rows.
#[test]
fn a_list_of_the_same_folder_keeps_the_sort_and_window_that_wait_for_an_undo() {
    for behind_a_waiting_list in [false, true] {
        let mut held = held_undo(&format!("undo-r5-same-{behind_a_waiting_list}"), |h, touched, other| {
            mkdir(h, touched, "also");
            h.request(&list(other));
        });
        let (first, folder) = if behind_a_waiting_list {
            (list(&held.touched), held.touched.clone())
        } else {
            (r#"{"c":"undo"}"#.to_string(), held.other.clone())
        };
        held.send(&first);
        held.send(r#"{"c":"sort","by":"size","desc":true}"#);
        held.send(r#"{"c":"window","start":0,"count":1}"#);
        held.send(&list(&folder));
        assert!(held.h.said().is_empty(), "all four wait");
        let said = held.land_until(|said| said.lines().last().is_some_and(|line| line.contains(r#""t":"rows""#)));
        let kinds: Vec<String> = said.lines().filter_map(|line| field_str(line, "t")).collect();
        // Each list says its first rows, a sort says its listing and a window its rows.
        let mut owed = vec!["listed", "rows", "listed", "rows"];
        if behind_a_waiting_list {
            owed.splice(0..0, ["listed", "rows"]);
        }
        let answers: Vec<&str> = kinds.iter().map(String::as_str).filter(|kind| *kind != "undone").collect();
        assert_eq!(answers, owed, "one reply for each request, in order: {said}");
        assert_eq!(held.h.st.base, folder, "{said}");
    }
}
