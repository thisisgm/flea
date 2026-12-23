//! An undo closes every open no adopted listing drew, and nothing that settled.
use super::*;
use crate::backend::{
    dirsizeworker::Worker,
    outline,
    proto::{parse_request, Request},
    state::State,
};

fn state(dir: &TestDir) -> State {
    let (tx, _) = events::channel();
    let mut state = State::new(Worker::new(tx));
    state.base = dir.path().to_owned();
    state.listing = listed(dir, &[], "").listing;
    state.generation = 1;
    state
}

fn drew(state: &State) -> Option<String> {
    state
        .outline
        .drew(&state.base, &state.listing, state.generation)
}

#[test]
fn tree_outline_undo_closes_only_what_no_adopted_listing_drew() {
    let dir = TestDir::new("tree-outline-undo");
    dir.dir("A");
    dir.dir("B");
    let mut state = state(&dir);
    assert_eq!(drew(&state), None, "nothing is said before the first open");
    outline::request(&mut state, &[1], None, true, None, 32).unwrap();
    state.listing = listed(&dir, &["B"], "").listing;
    state.generation = 2;
    assert_eq!(
        drew(&state).unwrap(),
        r#"{"t":"outlinedrew","listing":2,"drawn":[1],"left":[]}"#
    );
    let Request::Outline { settle, undo, .. } = parse_request(r#"{"c":"outline","settle":[1]}"#)
    else {
        panic!("not an outline request")
    };
    assert!(!undo);
    state.outline.settle(&settle);
    outline::request(&mut state, &[0, 1], None, true, None, 32).unwrap();
    state.generation = 3;
    assert_eq!(
        drew(&state).unwrap(),
        r#"{"t":"outlinedrew","listing":3,"drawn":[],"left":[2]}"#,
        "only A is new"
    );
    let Request::Outline { undo, settle, .. } = parse_request(r#"{"c":"outline","undo":true}"#)
    else {
        panic!("not an outline request")
    };
    assert!(undo && settle.is_empty());
    state.outline.undo();
    assert!(!state.outline.open.contains(&dir.join("A")), "A never drew");
    assert!(state.outline.open.contains(&dir.join("B")), "B settled");
    outline::request(&mut state, &[1], None, false, None, 32).unwrap();
    assert!(state.outline.open.is_empty(), "B still closes");
}

#[test]
fn tree_outline_a_late_settle_leaves_a_newer_open_of_the_folder_out() {
    let dir = TestDir::new("tree-outline-late-settle");
    dir.dir("A");
    let mut state = state(&dir);
    outline::request(&mut state, &[0], None, true, None, 32).unwrap();
    outline::request(&mut state, &[0], None, false, None, 32).unwrap();
    outline::request(&mut state, &[0], None, true, None, 32).unwrap();
    state.outline.settle(&[1]);
    state.outline.undo();
    assert!(state.outline.open.is_empty(), "the second open never drew");
}

#[test]
fn tree_outline_a_folder_whose_name_is_not_utf8_settles() {
    use std::os::unix::ffi::OsStrExt;
    let dir = TestDir::new("tree-outline-raw-name");
    std::fs::create_dir(dir.path().join(std::ffi::OsStr::from_bytes(b"col\xff"))).unwrap();
    let mut state = state(&dir);
    let name = state.listing.name(0).to_owned();
    outline::request(&mut state, &[0], None, true, None, 32).unwrap();
    state.listing = listed(&dir, &[&name], "").listing;
    assert!(state.listing.outline_open.contains_key(&name));
    assert!(drew(&state).unwrap().contains(r#""drawn":[1],"left":[]"#));
}
