use super::{due, due_at, Wait, SHOW_AFTER_MS};

#[test]
fn a_wait_is_due_only_once_it_has_lasted_the_delay() {
    assert_eq!(SHOW_AFTER_MS, 1000);
    assert_eq!(due_at(250), 1250);
    assert!(!due(250, 1249));
    assert!(due(250, 1250));
    assert_eq!(due_at(u64::MAX), u64::MAX);
}

#[test]
fn a_wait_begins_when_first_seen_and_ends_when_not_seen() {
    let mut wait = Wait::default();
    assert_eq!(wait.held_until(0), None);
    assert!(!wait.observe(true, 100));
    assert_eq!(wait.held_until(100), Some(1100));
    // Later sightings never put the wait off.
    assert!(!wait.observe(true, 900));
    assert_eq!(wait.held_until(900), Some(1100));
    assert!(wait.observe(true, 1100));
    assert_eq!(wait.held_until(1100), None);
    // An ended wait draws nothing and a new one starts its own delay.
    assert!(!wait.observe(false, 1200));
    assert_eq!(wait.held_until(1200), None);
    assert!(!wait.observe(true, 1300));
    assert_eq!(wait.held_until(1300), Some(2300));
}
