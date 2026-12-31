use super::super::{
    action_key_tests::drain,
    model::Model,
    wire::{self, text, Wire},
};
use crate::jsondoc::{self, Json};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

thread_local!(static CLOCK: Cell<Option<Instant>> = const { Cell::new(None) });

fn clock() -> Instant {
    CLOCK.get().unwrap()
}

fn advance(ms: u64) {
    CLOCK.set(Some(clock() + Duration::from_millis(ms)));
}

fn lists(m: &mut Model, wire: &mut Wire, line: Option<&str>) -> usize {
    if let Some(line) = line {
        m.receive(jsondoc::parse(line).unwrap(), wire).unwrap();
    }
    m.relist_due(wire).unwrap();
    drain(wire)
        .iter()
        .filter(|v| text(v, "c") == "list")
        .count()
}

const CHANGED: &str = r#"{"t":"changed","path":"/w"}"#;
const LISTED: &str = r#"{"t":"listed","n":3,"path":"/w"}"#;

fn opened(wire: &mut Wire) -> Model {
    CLOCK.set(Some(Instant::now()));
    let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
    (m.relist.clock, m.relist.origin) = (clock, clock());
    m.open(PathBuf::from("/w"), wire).unwrap();
    // The opening list was slow, and that alone rests nothing.
    advance(900);
    lists(&mut m, wire, Some(LISTED));
    m
}

// Ten seconds of a changed line every 100 ms, the backend's own rhythm, against lists that cost `cost` ms.
fn written_to(cost: u64) -> usize {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = opened(&mut wire);
    let (mut count, mut lands) = (0, None);
    for at in 0..1000_u64 {
        let line = (at % 10 == 0).then_some(CHANGED);
        let sent = lists(&mut m, &mut wire, line);
        if sent > 0 {
            count += sent;
            lands = Some(at + cost / 10);
        }
        if lands == Some(at) {
            lands = None;
            assert_eq!(lists(&mut m, &mut wire, Some(LISTED)), 0);
        }
        advance(10);
    }
    wire::finish(wire, reader);
    count
}

#[test]
fn a_folder_kept_busy_is_listed_at_todays_rhythm_when_cheap_and_rested_when_costly() {
    assert_eq!(written_to(0), 100, "a small folder follows every line");
    assert_eq!(
        written_to(60),
        10,
        "twenty times the 50 ms over a small folder"
    );
    assert_eq!(written_to(1000), 3, "never more than three seconds apart");
}

#[test]
fn the_first_change_lists_at_once_and_the_last_one_is_always_listed() {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = opened(&mut wire);
    assert_eq!(lists(&mut m, &mut wire, Some(CHANGED)), 1);
    // The last write of the burst lands while the list is out.
    assert_eq!(lists(&mut m, &mut wire, Some(CHANGED)), 0);
    advance(70);
    assert_eq!(lists(&mut m, &mut wire, Some(LISTED)), 0);
    let due = m.relist_deadline().unwrap();
    assert_eq!(due - clock(), Duration::from_millis(1200));
    advance(1199);
    assert_eq!(lists(&mut m, &mut wire, None), 0);
    advance(1);
    assert_eq!(lists(&mut m, &mut wire, None), 1);
    lists(&mut m, &mut wire, Some(LISTED));
    assert_eq!(
        m.relist_deadline(),
        None,
        "nothing owed, so nothing wakes the loop"
    );
    // Quiet again: the next change is as fast as the first.
    advance(5000);
    assert_eq!(lists(&mut m, &mut wire, Some(CHANGED)), 1);
    wire::finish(wire, reader);
}

#[test]
fn an_own_operation_and_another_folder_wait_for_no_rest() {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = opened(&mut wire);
    lists(&mut m, &mut wire, Some(CHANGED));
    // A rename answered while the costly re-list is out.
    m.refresh(&mut wire).unwrap();
    advance(700);
    assert_eq!(lists(&mut m, &mut wire, Some(LISTED)), 1);
    advance(700);
    lists(&mut m, &mut wire, Some(LISTED));
    assert_eq!(
        lists(&mut m, &mut wire, Some(CHANGED)),
        0,
        "the watch still rests"
    );
    m.refresh(&mut wire).unwrap();
    assert_eq!(
        drain(&mut wire)
            .iter()
            .filter(|v| text(v, "c") == "list")
            .count(),
        1
    );
    lists(&mut m, &mut wire, Some(LISTED));
    lists(&mut m, &mut wire, Some(CHANGED));
    m.open(PathBuf::from("/x"), &mut wire).unwrap();
    lists(
        &mut m,
        &mut wire,
        Some(r#"{"t":"listed","n":1,"path":"/x"}"#),
    );
    assert_eq!(
        m.relist_deadline(),
        None,
        "the debt stayed with the folder left"
    );
    assert_eq!(
        lists(&mut m, &mut wire, Some(r#"{"t":"changed","path":"/x"}"#)),
        1
    );
    assert_eq!(m.pending.as_deref(), Some(Path::new("/x")));
    wire::finish(wire, reader);
}

#[test]
fn a_failed_navigation_preserves_the_current_folders_owed_relist() {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = opened(&mut wire);
    // Take a slow watched re-list (160 ms) so the next change rests for 3 s.
    assert_eq!(lists(&mut m, &mut wire, Some(CHANGED)), 1);
    advance(160);
    assert_eq!(lists(&mut m, &mut wire, Some(LISTED)), 0);
    // Last write arrives during the rest; deadline is set for /w.
    assert_eq!(lists(&mut m, &mut wire, Some(CHANGED)), 0);
    assert!(m.relist_deadline().is_some(), "relist for /w must be owed");
    // User tries to open /x, which fails with permission denied.
    m.open(PathBuf::from("/x"), &mut wire).unwrap();
    drain(&mut wire);
    assert_eq!(
        lists(
            &mut m,
            &mut wire,
            Some(r#"{"t":"error","where":"scan","path":"/x","msg":"permission denied"}"#)
        ),
        0
    );
    assert_eq!(m.path, Path::new("/w"));
    assert!(
        m.relist_deadline().is_some(),
        "failed navigation to /x must preserve /w's owed relist"
    );
    advance(3000);
    assert_eq!(
        lists(&mut m, &mut wire, None),
        1,
        "owed relist of /w must fire once the rest expires"
    );
    assert_eq!(m.pending.as_deref(), Some(Path::new("/w")));
    wire::finish(wire, reader);
}

#[path = "relist_input_tests.rs"]
mod input;
#[path = "relist_r2_tests.rs"]
mod r2;
#[path = "relist_fixture_tests.rs"]
mod fixture;
#[path = "relist_r3_tests.rs"]
mod r3;
#[path = "relist_r4_tests.rs"]
mod r4;
#[path = "relist_r4_jump_tests.rs"]
mod r4_jump;
#[path = "relist_r5_tests.rs"]
mod r5;
#[path = "relist_r6_tests.rs"]
mod r6;
#[path = "relist_r6_surface_tests.rs"]
mod r6_surface;
#[path = "relist_r7_tests.rs"]
mod r7;
#[path = "relist_r8_tests.rs"]
mod r8;
#[path = "relist_r8_cursor_tests.rs"]
mod r8_cursor;
#[path = "relist_r8_modal_tests.rs"]
mod r8_modal;
#[path = "relist_r9_tests.rs"]
mod r9;
#[path = "relist_r9_overlay_tests.rs"]
mod r9_overlay;
#[path = "relist_r10_tests.rs"]
mod r10;
#[path = "relist_r10_menu_tests.rs"]
mod r10_menu;
#[path = "relist_r12_tests.rs"]
mod r12;
#[path = "relist_r13_tests.rs"]
mod r13;
#[path = "relist_r18_tests.rs"]
mod r18;
