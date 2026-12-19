use super::*;
use std::path::PathBuf;

fn english() -> I18n {
    let none = PathBuf::from("/nonexistent/flea-gui-airdrop-machine");
    I18n::load(flea::i18n::Paths {
        omarchy: none.clone(),
        language_file: none,
        catalogs: Vec::new(),
    })
}

// A marked root of the test's own for the machine's AirDrop state.
fn machine_dir(tag: &str) -> PathBuf {
    let output = std::process::Command::new("mktemp")
        .args(["-d", &format!("/tmp/flea-airdrop-machine-{tag}.XXXXXXXX")])
        .output()
        .unwrap();
    assert!(output.status.success());
    let root = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
    root
}

const UP: &str = r#"{"event":"ready","interface":"awdl0"}"#;

// A window whose doctor said ready, sharing the machine's state under `dir`, or keeping to itself without one.
fn window(dir: Option<&PathBuf>) -> AirDrop {
    let mut air = AirDrop {
        shared: dir.map_or_else(Shared::default, |d| Shared::at(d.clone())),
        ..AirDrop::default()
    };
    air.facts("/usr/bin/flea-airdrop");
    air.adapter = Adapter {
        readiness: Readiness::Ready,
        card: "Intel AX210".into(),
    };
    air
}

// The look the Shell takes off the window's thread before each step.
fn seen(air: &AirDrop) -> Seen {
    air.shared.probe().seen()
}

// The look off the window's thread, which takes the machine's lock when `claim` and no radio is up.
fn claimed(air: &mut AirDrop, claim: bool) -> Seen {
    let probe = air.shared.probe();
    let seen = probe.seen();
    air.shared.offer(
        (claim && seen.radio == Radio::Off)
            .then(|| probe.claim())
            .flatten(),
    );
    seen
}

// Receiving On as the Shell asks it: take the look, then apply its writes.
fn on(air: &mut AirDrop, i18n: &I18n) -> Vec<Act> {
    let claim = air.claims();
    let seen = claimed(air, claim);
    let acts = air.turn_on("/d", i18n, &seen);
    air.shared.flush();
    acts
}

// Receiving Off, then the stop it asks of another window's radio, as airdrop_acts carries it out.
fn off(air: &mut AirDrop) -> Vec<Act> {
    let acts = air.turn_off();
    if acts.contains(&Act::AskStop) {
        air.shared.probe().ask_stop();
    }
    acts
}

fn opened(air: &mut AirDrop, now_ms: u64) -> Vec<Act> {
    let seen = seen(air);
    air.menu_opened(now_ms, &seen)
}

fn tick(air: &mut AirDrop, i18n: &I18n) -> (Vec<Act>, bool) {
    let claim = air.waits() && air.claims();
    let seen = claimed(air, claim);
    let ticked = air.tick(0, i18n, &seen);
    air.shared.flush();
    ticked
}

fn looked(air: &mut AirDrop) -> Vec<Act> {
    let seen = seen(air);
    air.look(&seen)
}

fn start(acts: &[Act], proc: Proc) -> Option<u64> {
    acts.iter().find_map(|act| match act {
        Act::Start(p, generation, _) if *p == proc => Some(*generation),
        _ => None,
    })
}

#[test]
fn a_second_window_reads_the_first_windows_radio_and_never_starts_its_own() {
    let dir = machine_dir("read");
    let i18n = english();
    let (mut first, mut second) = (window(Some(&dir)), window(Some(&dir)));
    let radio =
        start(&on(&mut first, &i18n), Proc::Radio).expect("the first window takes the radio");
    assert!(on(&mut second, &i18n)
        .iter()
        .all(|a| !matches!(a, Act::Start(..))));
    assert!(
        second.page("/d", "h").receiving,
        "the second window's page shows the radio on"
    );
    assert!(
        start(&opened(&mut second, 0), Proc::Browse).is_none(),
        "nothing to browse until awdl0 is up"
    );
    second.menu_closed();
    first.line(Proc::Radio, radio, UP, 0, &i18n);
    let acts = opened(&mut second, 0);
    let browse = start(&acts, Proc::Browse).expect("the second window browses the first's radio");
    assert!(start(&acts, Proc::Radio).is_none() && start(&acts, Proc::Receive).is_none());
    second.line(
        Proc::Browse,
        browse,
        r#"{"event":"peer","id":"02:00:00:00:00:01","name":"iPhone","phone":true}"#,
        0,
        &i18n,
    );
    assert_eq!(second.devices().len(), 1, "and lists what it found");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn receiving_off_in_the_second_window_stops_the_first_windows_radio_on_its_next_look() {
    let dir = machine_dir("stop");
    let i18n = english();
    let (mut first, mut second) = (window(Some(&dir)), window(Some(&dir)));
    let radio = start(&on(&mut first, &i18n), Proc::Radio).unwrap();
    first.line(Proc::Radio, radio, UP, 0, &i18n);
    looked(&mut second);
    assert!(second.watch(), "a reader watches the owner's radio");
    assert!(second.page("/d", "h").receiving);
    let acts = off(&mut second);
    assert!(
        !acts.contains(&Act::Stop(Proc::Radio)),
        "a reader has no radio to stop"
    );
    assert!(!second.page("/d", "h").receiving);
    tick(&mut second, &i18n);
    assert!(
        !second.page("/d", "h").receiving,
        "the reader's own look before the owner's keeps Off"
    );
    assert!(first.watch());
    let (acts, going) = tick(&mut first, &i18n);
    assert!(
        acts.contains(&Act::Stop(Proc::Radio)) && acts.contains(&Act::Stop(Proc::Receive)),
        "{acts:?}"
    );
    assert!(going);
    assert_eq!(
        tick(&mut first, &i18n),
        (Vec::new(), false),
        "nothing left to watch"
    );
    assert!(
        tick(&mut second, &i18n).1,
        "the reader follows the teardown"
    );
    // cli is still giving Wi-Fi back: Receiving On waits and starts no second radio until its run exits.
    assert!(start(&on(&mut second, &i18n), Proc::Radio).is_none());
    assert!(second.page("/d", "h").receiving, "the waiting On shows on");
    assert!(!second.watch(), "the existing watch tries it again");
    assert!(start(&tick(&mut second, &i18n).0, Proc::Radio).is_none());
    first.ended(Proc::Radio, radio, 0, 0, &i18n);
    assert!(start(&tick(&mut second, &i18n).0, Proc::Radio).is_none());
    first.ended(Proc::Receive, 1, 0, 0, &i18n);
    assert!(start(&tick(&mut second, &i18n).0, Proc::Radio).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn receiving_on_while_this_windows_radio_goes_down_starts_it_once_cli_has_exited() {
    let i18n = english();
    let mut air = window(None);
    let radio = start(&on(&mut air, &i18n), Proc::Radio).unwrap();
    air.line(Proc::Radio, radio, UP, 0, &i18n);
    off(&mut air);
    let again = on(&mut air, &i18n);
    assert!(
        start(&again, Proc::Radio).is_none(),
        "no second radio inside cli's teardown"
    );
    assert!(air.page("/d", "h").receiving);
    assert!(start(&air.ended(Proc::Radio, radio, 0, 0, &i18n), Proc::Radio).is_none());
    assert!(start(&air.ended(Proc::Receive, 1, 0, 0, &i18n), Proc::Radio).is_some());
}

#[test]
fn receiving_off_takes_back_a_receiving_on_still_waiting_for_cli() {
    let i18n = english();
    let mut air = window(None);
    let radio = start(&on(&mut air, &i18n), Proc::Radio).unwrap();
    air.line(Proc::Radio, radio, UP, 0, &i18n);
    off(&mut air);
    on(&mut air, &i18n);
    off(&mut air);
    assert!(!air.page("/d", "h").receiving);
    assert!(
        start(&air.ended(Proc::Radio, radio, 0, 0, &i18n), Proc::Radio).is_none(),
        "the On taken back never starts"
    );
}

#[test]
fn receiving_on_in_a_reader_while_the_owners_radio_goes_down_still_stops_its_browse() {
    let dir = machine_dir("drain");
    let i18n = english();
    let (mut first, mut second) = (window(Some(&dir)), window(Some(&dir)));
    let radio = start(&on(&mut first, &i18n), Proc::Radio).unwrap();
    first.line(Proc::Radio, radio, UP, 0, &i18n);
    start(&opened(&mut second, 0), Proc::Browse).expect("the reader browses the owner's radio");
    off(&mut first);
    let acts = on(&mut second, &i18n);
    assert!(acts.contains(&Act::Stop(Proc::Browse)), "{acts:?}");
    assert!(start(&acts, Proc::Radio).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

// A reader browsing the owner's radio when it went down and cli has exited, at time zero.
fn reader_after_the_owner_let_go(tag: &str) -> (PathBuf, AirDrop) {
    let dir = machine_dir(tag);
    let i18n = english();
    let (mut first, mut second) = (window(Some(&dir)), window(Some(&dir)));
    let radio = start(&on(&mut first, &i18n), Proc::Radio).unwrap();
    first.line(Proc::Radio, radio, UP, 0, &i18n);
    start(&opened(&mut second, 0), Proc::Browse).expect("the reader browses the owner's radio");
    off(&mut first);
    first.ended(Proc::Receive, 1, 0, 0, &i18n);
    first.ended(Proc::Radio, radio, 0, 0, &i18n);
    (dir, second)
}

#[test]
fn a_reader_that_takes_the_radio_still_stops_the_browse_it_had() {
    let (dir, mut second) = reader_after_the_owner_let_go("take");
    let acts = on(&mut second, &english());
    assert!(acts.contains(&Act::Stop(Proc::Browse)), "{acts:?}");
    assert!(start(&acts, Proc::Radio).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reader_whose_card_is_not_ready_still_stops_the_browse_it_had() {
    let (dir, mut second) = reader_after_the_owner_let_go("stale");
    second.adapter = Adapter::default();
    let acts = on(&mut second, &english());
    assert!(acts.contains(&Act::Stop(Proc::Browse)), "{acts:?}");
    assert!(
        acts.iter().any(|a| matches!(a, Act::Say(_, true))),
        "{acts:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn receiving_back_on_in_the_reader_preserves_the_owners_stop_request() {
    let dir = machine_dir("keep");
    let i18n = english();
    let (mut first, mut second) = (window(Some(&dir)), window(Some(&dir)));
    let radio = start(&on(&mut first, &i18n), Proc::Radio).unwrap();
    first.line(Proc::Radio, radio, UP, 0, &i18n);
    looked(&mut second);
    off(&mut second);
    assert!(on(&mut second, &i18n)
        .iter()
        .all(|a| !matches!(a, Act::Start(..))));
    assert!(second.page("/d", "h").receiving);
    assert!(tick(&mut first, &i18n).0.contains(&Act::Stop(Proc::Radio)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn receiving_off_while_a_readers_on_waits_for_its_look_still_stops_the_owner() {
    let dir = machine_dir("rewait");
    let i18n = english();
    let (mut first, mut second) = (window(Some(&dir)), window(Some(&dir)));
    let radio = start(&on(&mut first, &i18n), Proc::Radio).unwrap();
    first.line(Proc::Radio, radio, UP, 0, &i18n);
    looked(&mut second);
    off(&mut second);
    // The On's look is not back when the second Off lands.
    second.ask_on("/d");
    assert!(off(&mut second).contains(&Act::AskStop));
    let (acts, _) = tick(&mut first, &i18n);
    assert!(acts.contains(&Act::Stop(Proc::Radio)), "{acts:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_menu_shut_while_its_look_ran_starts_no_browse() {
    let dir = machine_dir("menushut");
    let i18n = english();
    let (mut first, mut second) = (window(Some(&dir)), window(Some(&dir)));
    let radio = start(&on(&mut first, &i18n), Proc::Radio).unwrap();
    first.line(Proc::Radio, radio, UP, 0, &i18n);
    // A menu open asks its look under the shut-menu count, and the menu shuts before the look lands.
    let (asked, look) = (second.menus, seen(&second));
    second.menu_closed();
    assert_ne!(second.menus, asked, "a shut counts up");
    assert!(second.menu_looked(0, &look, asked).is_empty());
    // The next open reads the same state under the new count, so the count alone decides, and it browses.
    let reopened = second.menus;
    let next = second.menu_looked(0, &look, reopened);
    assert!(
        start(&next, Proc::Browse).is_some(),
        "the next open's look browses"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reader_whose_menu_is_open_browses_once_the_owners_radio_comes_up() {
    let dir = machine_dir("up");
    let i18n = english();
    let (mut first, mut second) = (window(Some(&dir)), window(Some(&dir)));
    let radio = start(&on(&mut first, &i18n), Proc::Radio).unwrap();
    assert!(start(&opened(&mut second, 0), Proc::Browse).is_none());
    first.line(Proc::Radio, radio, UP, 0, &i18n);
    let (acts, going) = tick(&mut second, &i18n);
    assert!(start(&acts, Proc::Browse).is_some(), "{acts:?}");
    assert!(going);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_owners_radio_going_down_takes_the_readers_devices_and_browse_with_it() {
    let dir = machine_dir("down");
    let i18n = english();
    let (mut first, mut second) = (window(Some(&dir)), window(Some(&dir)));
    let radio = start(&on(&mut first, &i18n), Proc::Radio).unwrap();
    first.line(Proc::Radio, radio, UP, 0, &i18n);
    let browse = start(&opened(&mut second, 0), Proc::Browse).unwrap();
    second.line(
        Proc::Browse,
        browse,
        r#"{"event":"peer","id":"02:00:00:00:00:01","name":"iPhone","phone":true}"#,
        0,
        &i18n,
    );
    first.line(Proc::Radio, radio, cli::RADIO_EXPIRED, 0, &i18n);
    first.ended(Proc::Radio, radio, 1, 0, &i18n);
    let (acts, going) = tick(&mut second, &i18n);
    assert!(acts.contains(&Act::Stop(Proc::Browse)) && acts.contains(&Act::Refresh));
    assert!(going && second.devices().is_empty() && !second.page("/d", "h").receiving);
    first.ended(Proc::Receive, 1, 0, 0, &i18n);
    let (acts, going) = tick(&mut second, &i18n);
    assert!(acts.contains(&Act::ReconcileFolder) && !going);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_window_that_closes_lets_go_of_the_machines_radio() {
    let dir = machine_dir("close");
    let i18n = english();
    let mut first = window(Some(&dir));
    start(&on(&mut first, &i18n), Proc::Radio).unwrap();
    drop(first);
    let mut second = window(Some(&dir));
    looked(&mut second);
    assert!(!second.page("/d", "h").receiving);
    assert!(start(&on(&mut second, &i18n), Proc::Radio).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_a_runtime_dir_each_window_keeps_its_own_radio_and_watches_nothing() {
    let i18n = english();
    let mut air = window(None);
    assert!(start(&on(&mut air, &i18n), Proc::Radio).is_some());
    assert!(!air.watch());
}

#[path = "airdrop_browse_tests.rs"]
mod browse;

#[path = "airdrop_queue_tests.rs"]
mod queue;

#[path = "airdrop_received_tests.rs"]
mod received;
