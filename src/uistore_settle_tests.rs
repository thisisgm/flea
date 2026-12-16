use super::Store;
use crate::backend::testdir::TestDir;
use crate::{jsondoc, uischema};
use std::fs;

#[test]
fn canonical_state_is_returned_without_a_write() {
    let dir = TestDir::new("settle-read-canonical");
    let store = Store::at(&dir.dir("state"), &dir.dir("config"));
    let patch = jsondoc::parse(r#"{"shelf":{"enabled":true}}"#).unwrap();
    let expected = store.update(&patch).unwrap();
    fs::remove_file(store.lock_file()).unwrap();
    fs::create_dir(store.lock_file()).unwrap();

    let (state, error) = store.settle_and_read();

    assert!(error.is_none(), "{error:?}");
    assert_eq!(state, expected);
    assert_eq!(
        fs::read_to_string(store.file()).unwrap(),
        jsondoc::render(&expected)
    );
}

#[test]
fn first_launch_returns_defaults_and_legacy_launch_returns_migrated_state() {
    let dir = TestDir::new("settle-read-legacy");
    let store = Store::at(&dir.dir("state"), &dir.dir("config"));
    assert_eq!(store.settle_and_read(), (uischema::defaults(), None));
    assert!(!store.file().exists());

    fs::create_dir_all(dir.join("config/flea")).unwrap();
    fs::write(
        store.legacy(),
        r#"{"hiddenCols":["size","date","kind","mode"]}"#,
    )
    .unwrap();
    let expected = store.read();

    assert_eq!(store.settle_and_read(), (expected.clone(), None));
    assert_eq!(
        expected.get("columns").unwrap().as_array().unwrap().len(),
        1
    );
    assert_eq!(store.read(), expected);
    assert!(store.file().is_file());
}

#[test]
fn rewrite_refusal_returns_the_readable_state_and_error() {
    let dir = TestDir::new("settle-read-refused");
    let store = Store::at(&dir.dir("state"), &dir.dir("config"));
    fs::create_dir_all(dir.join("state/flea")).unwrap();
    let original = r#"{"shelf":{"enabled":true}}"#;
    fs::write(store.file(), original).unwrap();
    fs::create_dir(store.lock_file()).unwrap();

    let (state, error) = store.settle_and_read();

    assert!(error.is_some());
    assert_eq!(state, store.read());
    assert_eq!(fs::read_to_string(store.file()).unwrap(), original);
}
