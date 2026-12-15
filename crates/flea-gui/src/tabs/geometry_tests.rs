//! A tab lift asks hyprctl only inside a Hyprland session.
use super::in_session;
use std::ffi::OsStr;

#[test]
fn only_a_hyprland_signature_asks_hyprctl() {
    assert!(!in_session(None), "no signature is another desktop");
    assert!(
        !in_session(Some(OsStr::new(""))),
        "an empty signature is absent"
    );
    assert!(
        !in_session(Some(OsStr::new(".."))),
        "a parent path is no session"
    );
    assert!(
        !in_session(Some(OsStr::new("a/b"))),
        "a nested path is no session"
    );
    assert!(in_session(Some(OsStr::new("abc123_1700000000_42"))));
}
