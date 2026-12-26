use super::super::Replay;
use super::*;
use crate::backend::renamecompat::batch::fake::{nfs, serve};
use crate::backend::testdir::TestDir;
use std::path::PathBuf;

fn step(from: PathBuf, to: PathBuf, identity: &ItemIdentity) -> Step {
    Step::Moved {
        from,
        to,
        before: identity.clone(),
        after: identity.clone(),
        rename_fat: false,
    }
}

fn entry(steps: Vec<Step>) -> Entry {
    Entry {
        op: "move".into(),
        steps,
    }
}

fn fixture(dir: &TestDir) -> Entry {
    let a = dir.file("a", "a");
    let b = dir.file("b", "b");
    let identity = ItemIdentity::inspect(&a).unwrap();
    entry(vec![
        step(a, dir.join("x"), &identity),
        step(b, dir.join("y"), &identity),
    ])
}

#[test]
fn capture_looks_overlap_on_a_server_and_stay_serial_locally() {
    let dir = TestDir::new("redo-capture");
    {
        let local = serve(None, 0, false);
        Replay::capture(fixture(&dir), vec![]).unwrap().unwrap();
        assert_eq!(local.0.most_captures(), 1);
    }
    let _mount = nfs(&dir);
    let remote = serve(None, 2, false);
    Replay::capture(fixture(&dir), vec![]).unwrap().unwrap();
    assert_eq!(remote.0.most_captures(), 2);
}

#[test]
fn staged_sources_are_left_for_replay() {
    let dir = TestDir::new("redo-stage-capture");
    let a = dir.file("a", "a");
    let identity = ItemIdentity::inspect(&a).unwrap();
    let staged = dir.join("not-on-disk");
    let entry = entry(vec![
        step(a, staged.clone(), &identity),
        step(staged, dir.join("done"), &identity),
    ]);
    let _mount = nfs(&dir);
    let replay = Replay::capture(entry, vec![]).unwrap().unwrap();
    let (_, saved) = replay.steps_data();
    assert!(saved[0].1.is_some());
    assert!(saved[1].1.is_none());
}

#[test]
fn capture_keeps_the_first_steps_error_when_a_later_input_is_missing() {
    let dir = TestDir::new("redo-capture-order");
    let a = dir.file("a", "a");
    let identity = ItemIdentity::inspect(&a).unwrap();
    let parent = dir.join("missing-parent");
    let entry = entry(vec![
        step(a, parent.join("x"), &identity),
        step(dir.join("missing-input"), dir.join("y"), &identity),
    ]);
    let _mount = nfs(&dir);
    let failure = Replay::capture(entry, vec![]).unwrap().err().unwrap();
    assert_eq!(failure.path, parent.to_str().unwrap());
}
