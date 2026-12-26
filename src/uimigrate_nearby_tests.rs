// The 0.6.2 nearby hosts default: on once per profile, and never again after the stamp.
use super::{newer_than_known, NEARBY_DEFAULT};
use crate::backend::testdir::TestDir;
use crate::jsondoc::{self, Json};
use crate::uischema::{self, EMPTY_VERSION, MENU_VERSION, NEARBY_VERSION, STATE_VERSION};
use crate::uistate::{from_file, patched};
use crate::uistore::Store;
use std::fs;

// What 0.6.1 stores: its own three stamps and the off default it wrote for everyone.
const V061: &str = r#"{"stateVersion":4,"menuVersion":2,"emptyVersion":1,"density":"tight","later":7,"places":{"showRecent":true,"showUnmounted":false,"nearbyHosts":false}}"#;

fn place(state: &Json, key: &str) -> Option<bool> {
    state.get("places")?.get(key).and_then(Json::as_bool)
}

fn nearby(state: &Json) -> Option<bool> {
    place(state, "nearbyHosts")
}

fn stamp(state: &Json, key: &str) -> Option<f64> {
    state.get(key).and_then(Json::as_f64)
}

fn parsed(text: &str) -> Json {
    jsondoc::parse(text).expect("the document parses")
}

fn store_with(d: &TestDir, text: &str) -> Store {
    let store = Store::at(&d.dir("state"), &d.dir("config"));
    d.dir("state/flea");
    fs::write(d.join("state/flea/ui.json"), text).expect("seed the state file");
    store
}

fn text_on_disk(d: &TestDir) -> String {
    fs::read_to_string(d.join("state/flea/ui.json")).expect("state file")
}

#[test]
fn a_0_6_1_file_turns_nearby_hosts_on_and_keeps_everything_else() {
    let read = from_file(V061);
    assert_eq!(nearby(&read), Some(true));
    assert_eq!(stamp(&read, NEARBY_VERSION), Some(NEARBY_DEFAULT));
    assert_eq!(place(&read, "showRecent"), Some(true));
    assert_eq!(place(&read, "showUnmounted"), Some(false));
    assert_eq!(read.get("density").and_then(Json::as_str), Some("tight"));
    assert_eq!(stamp(&read, "later"), Some(7.0));
}

#[test]
fn every_unstamped_file_reads_nearby_hosts_on() {
    for text in [
        "{}",
        r#"{"places":{"nearbyHosts":true}}"#,
        r#"{"places":{"nearbyHosts":"no"}}"#,
        r#"{"places":7}"#,
        r#"{"nearbyVersion":0,"places":{"nearbyHosts":false}}"#,
        r#"{"nearbyVersion":"one","places":{"nearbyHosts":false}}"#,
    ] {
        let read = from_file(text);
        assert_eq!(nearby(&read), Some(true), "{text}");
        assert_eq!(stamp(&read, NEARBY_VERSION), Some(NEARBY_DEFAULT), "{text}");
    }
}

#[test]
fn a_stamped_file_keeps_its_choice_and_its_stamp() {
    for version in [1, 2] {
        for on in [false, true] {
            let read = from_file(&format!(
                r#"{{"stateVersion":4,"nearbyVersion":{version},"places":{{"nearbyHosts":{on}}}}}"#
            ));
            assert_eq!(nearby(&read), Some(on), "{version}");
            assert_eq!(stamp(&read, NEARBY_VERSION), Some(f64::from(version)));
        }
    }
}

#[test]
fn one_settle_migrates_the_file_and_a_later_off_outlives_every_launch() {
    let d = TestDir::new("nearby-settle");
    let store = store_with(&d, V061);
    let (state, error) = store.settle_and_read();
    assert_eq!((nearby(&state), error), (Some(true), None));
    let disk = parsed(&text_on_disk(&d));
    assert_eq!(nearby(&disk), Some(true));
    assert_eq!(stamp(&disk, NEARBY_VERSION), Some(NEARBY_DEFAULT));

    store
        .update(&parsed(r#"{"places":{"nearbyHosts":false}}"#))
        .expect("switch it off");
    let chosen = text_on_disk(&d);
    for _ in 0..3 {
        let launch = Store::at(&d.dir("state"), &d.dir("config"));
        let (state, error) = launch.settle_and_read();
        assert_eq!((nearby(&state), error), (Some(false), None));
    }
    assert_eq!(text_on_disk(&d), chosen, "a later launch writes nothing");
}

#[test]
fn an_off_that_is_the_first_write_wins() {
    let d = TestDir::new("nearby-first-write");
    let store = store_with(&d, V061);
    store
        .update(&parsed(r#"{"places":{"nearbyHosts":false}}"#))
        .expect("the first write opts out");
    store.settle().expect("a late settle");
    let disk = parsed(&text_on_disk(&d));
    assert_eq!(nearby(&disk), Some(false));
    assert_eq!(stamp(&disk, NEARBY_VERSION), Some(NEARBY_DEFAULT));
}

#[test]
fn the_stamp_leaves_older_versions_able_to_read_the_file() {
    let read = from_file(V061);
    // 0.4.0 to 0.6.1 refuse a stateVersion above 4 and keep an unknown top-level key as read.
    assert_eq!(stamp(&read, STATE_VERSION), Some(4.0));
    assert_eq!(stamp(&read, MENU_VERSION), Some(2.0));
    assert_eq!(stamp(&read, EMPTY_VERSION), Some(1.0));
    assert!(!newer_than_known(&read));
    let later = r#"{"stateVersion":4,"nearbyVersion":9}"#;
    assert!(!newer_than_known(&parsed(later)));
    assert!(newer_than_known(&parsed(r#"{"stateVersion":5}"#)));
}

#[test]
fn a_fresh_profile_is_on_and_stamped_and_no_patch_sets_the_stamp() {
    let fresh = uischema::defaults();
    assert_eq!(nearby(&fresh), Some(true));
    assert_eq!(stamp(&fresh, NEARBY_VERSION), Some(NEARBY_DEFAULT));
    let refused =
        patched(&fresh, &parsed(r#"{"nearbyVersion":0}"#)).expect_err("the stamp is Flea's own");
    assert!(refused.contains(NEARBY_VERSION), "{refused}");
}
