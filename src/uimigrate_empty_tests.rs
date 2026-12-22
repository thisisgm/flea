// The 0.6.0 still empty folder: both switches off once per profile, and never again after the stamp.
use super::EMPTY_STILL;
use crate::backend::testdir::TestDir;
use crate::jsondoc::{self, Json};
use crate::uischema::{self, EMPTY_VERSION, STATE_VERSION};
use crate::uistate::{from_file, patched};
use crate::uistore::Store;
use std::fs;
use std::os::unix::fs::MetadataExt;

const BOTH_ON: &str =
    r#"{"stateVersion":4,"menuVersion":2,"emptyFolderOmi":true,"emptyFolderRotate":true}"#;

fn switches(state: &Json) -> (Option<bool>, Option<bool>) {
    let read = |key: &str| state.get(key).and_then(Json::as_bool);
    (read("emptyFolderOmi"), read("emptyFolderRotate"))
}

fn stamp(state: &Json) -> Option<f64> {
    state.get(EMPTY_VERSION).and_then(Json::as_f64)
}

fn patch(text: &str) -> Json {
    jsondoc::parse(text).expect("the patch parses")
}

fn store_with(d: &TestDir, text: &str) -> Store {
    let store = Store::at(&d.dir("state"), &d.dir("config"));
    d.dir("state/flea");
    fs::write(d.join("state/flea/ui.json"), text).expect("seed the state file");
    store
}

fn on_disk(d: &TestDir) -> Json {
    jsondoc::parse(&fs::read_to_string(d.join("state/flea/ui.json")).expect("state file"))
        .expect("valid JSON on disk")
}

#[test]
fn every_unstamped_file_reads_both_switches_off_whatever_it_held() {
    for text in [
        "{}",
        BOTH_ON,
        r#"{"emptyFolderOmi":true}"#,
        r#"{"emptyFolderRotate":true}"#,
        r#"{"emptyFolderOmi":false,"emptyFolderRotate":true}"#,
        r#"{"emptyVersion":0,"emptyFolderOmi":true}"#,
        r#"{"emptyVersion":"one","emptyFolderRotate":true}"#,
    ] {
        let read = from_file(text);
        assert_eq!(switches(&read), (Some(false), Some(false)), "{text}");
        assert_eq!(stamp(&read), Some(EMPTY_STILL), "{text}");
    }
    let read = from_file(r#"{"stateVersion":4,"emptyFolderOmi":true,"density":"tight","later":7}"#);
    assert_eq!(read.get("density").and_then(Json::as_str), Some("tight"));
    assert_eq!(read.get("later").and_then(Json::as_f64), Some(7.0));
    assert_eq!(
        read.get(STATE_VERSION).and_then(Json::as_f64),
        Some(4.0),
        "0.4.0 to 0.5.x refuse a stateVersion above 4"
    );
}

#[test]
fn a_stamped_file_keeps_every_later_choice() {
    for (omi, rotate) in [(true, true), (true, false), (false, true), (false, false)] {
        for version in [1, 2] {
            let read = from_file(&format!(
                r#"{{"stateVersion":4,"emptyVersion":{version},"emptyFolderOmi":{omi},"emptyFolderRotate":{rotate}}}"#
            ));
            assert_eq!(switches(&read), (Some(omi), Some(rotate)));
            assert_eq!(
                stamp(&read),
                Some(f64::from(version)),
                "a stamp never rewinds"
            );
        }
    }
}

#[test]
fn one_settle_migrates_the_file_and_an_opt_in_outlives_every_later_launch() {
    let d = TestDir::new("empty-settle");
    let store = store_with(&d, BOTH_ON);
    let (state, error) = store.settle_and_read();
    assert_eq!(
        (switches(&state), error),
        ((Some(false), Some(false)), None)
    );
    assert_eq!(switches(&on_disk(&d)), (Some(false), Some(false)));
    assert_eq!(stamp(&on_disk(&d)), Some(EMPTY_STILL));
    let inode = |d: &TestDir| {
        fs::metadata(d.join("state/flea/ui.json"))
            .expect("state file")
            .ino()
    };
    let settled = inode(&d);
    store.settle_and_read();
    assert_eq!(inode(&d), settled, "the second launch writes nothing");

    store
        .update(&patch(r#"{"emptyFolderOmi":true}"#))
        .expect("opt in to Omi");
    store
        .update(&patch(r#"{"emptyFolderRotate":true}"#))
        .expect("opt in to the messages");
    let chosen = inode(&d);
    for _ in 0..3 {
        // Each launch opens its own store on the same file.
        let launch = Store::at(&d.dir("state"), &d.dir("config"));
        let (state, error) = launch.settle_and_read();
        assert_eq!((switches(&state), error), ((Some(true), Some(true)), None));
    }
    assert_eq!(inode(&d), chosen);
}

#[test]
fn an_opt_in_that_is_the_first_write_wins_and_a_stale_settle_leaves_it() {
    let d = TestDir::new("empty-race");
    let store = store_with(&d, BOTH_ON);
    let late = Store::at(&d.dir("state"), &d.dir("config"));
    store
        .update(&patch(r#"{"emptyFolderOmi":true}"#))
        .expect("the first write opts in");
    // The second window decided to settle before that write; under the lock it reads the stamped file.
    late.update(&Json::Obj(Vec::new())).expect("a late settle");
    assert_eq!(switches(&on_disk(&d)), (Some(true), Some(false)));
    assert_eq!(stamp(&on_disk(&d)), Some(EMPTY_STILL));
}

#[test]
fn no_patch_sets_the_stamp_and_a_fresh_profile_already_holds_it() {
    let fresh = uischema::defaults();
    assert_eq!(switches(&fresh), (Some(false), Some(false)));
    assert_eq!(stamp(&fresh), Some(EMPTY_STILL));
    for text in [
        r#"{"emptyVersion":0}"#,
        r#"{"emptyVersion":0,"emptyFolderOmi":true}"#,
    ] {
        let refused = patched(&fresh, &patch(text)).expect_err("the stamp is Flea's own");
        assert!(refused.contains(EMPTY_VERSION), "{refused}");
    }
}
