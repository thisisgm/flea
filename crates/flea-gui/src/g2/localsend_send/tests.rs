//! Window-level proof for the LocalSend leaf, card, keys and backend replies.
#[path = "tests_discovery.rs"]
mod discovery;
#[path = "tests_layout.rs"]
mod layout;
#[path = "tests_refresh.rs"]
mod refresh;
#[path = "tests_verdicts.rs"]
mod verdicts;

use crate::{
    backend::{Backend, Event},
    g2::send_share::join::Pipe,
    state::Shell,
};
use flea::ui_logic_send_share::{
    dialogue::{Phase, SCAN_EVERY},
    providers::Facts,
};
use gpui::{Context, Entity, KeyDownEvent, Keystroke, TestAppContext, VisualTestContext};
use std::{cell::Cell, rc::Rc};

const DEVICE: &str = "Clean Lemon";
const PATH: &str = "/files/report.pdf";

fn key(word: &'static str) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke::parse(word).unwrap(),
        is_held: false,
        prefer_character_input: false,
    }
}

fn seeded(backend: Backend, cx: &mut Context<Shell>) -> Shell {
    let mut shell = crate::state::tests::shell_with(backend, cx);
    let facts = Facts {
        localsend_command: "/usr/bin/localsend-cli".into(),
        ..Facts::default()
    };
    // Opening a menu is not a LocalSend discovery request.
    shell.menu.providers.sides[0].menu_opened(&Pipe(None), &facts, None, &[], 0);
    shell
}

fn open(entity: &Entity<Shell>, cx: &mut VisualTestContext) {
    entity.update_in(cx, |shell, window, cx| {
        shell.localsend_open(0, &[PATH.into()], window, cx);
    });
}

fn next(lines: &mut impl FnMut() -> Option<String>, want: &str) -> String {
    for _ in 0..24 {
        if let Some(line) = lines()
            && line.contains(want)
        {
            return line;
        }
    }
    panic!("no line carrying {want}");
}

fn asks(lines: &mut impl FnMut() -> Option<String>) -> Option<u64> {
    for _ in 0..24 {
        if let Some(line) = lines()
            && line.contains(r#""op":"peers""#)
        {
            return Some(id_of(&line, "id"));
        }
    }
    None
}

fn asked(lines: &mut impl FnMut() -> Option<String>) -> u64 {
    asks(lines).expect("a discovery ask")
}

fn id_of(line: &str, field: &str) -> u64 {
    let head = line
        .split(&format!(r#""{field}":"#))
        .nth(1)
        .unwrap_or_else(|| panic!("no {field} in {line}"));
    head.trim_start_matches('"')
        .split([',', '}'])
        .next()
        .unwrap()
        .trim_matches('"')
        .parse()
        .unwrap()
}

fn feed(cx: &mut VisualTestContext, entity: &Entity<Shell>, line: String) {
    entity.update_in(cx, |shell, window, cx| {
        shell.provider_event(0, &Event::Operations(line), window, cx);
    });
}

fn quiet(lines: &mut impl FnMut() -> Option<String>) {
    for _ in 0..24 {
        if lines().is_none() {
            break;
        }
    }
}

fn breathe(cx: &mut TestAppContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(SCAN_EVERY * 2));
    cx.run_until_parked();
}

fn peers(id: u64, found: bool, code: &str, reason: &str) -> String {
    let list = if found {
        format!(r#"[{{"name":"{DEVICE}","address":"10.0.0.7"}}]"#)
    } else {
        "[]".into()
    };
    format!(
        r#"{{"t":"localsendpeers","id":{id},"peers":{list},"reason":"{reason}","code":"{code}"}}"#
    )
}

fn sending(
    lines: &mut impl FnMut() -> Option<String>,
    cx: &mut VisualTestContext,
    entity: &Entity<Shell>,
) -> u64 {
    open(entity, cx);
    feed(cx, entity, peers(asked(lines), true, "", ""));
    entity.update_in(cx, |shell, window, cx| {
        assert!(shell.localsend_key(&key("enter"), window, cx));
    });
    id_of(&next(lines, r#""op":"send""#), "id")
}

#[gpui::test]
fn the_leaf_opens_one_card_that_holds_the_keyboard_and_asks_once(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let (entity, cx) = cx.add_window_view(|_, cx| seeded(backend, cx));
    entity.update_in(cx, |shell, window, cx| {
        assert!(!shell.localsend_showing());
        assert!(shell.localsend_layer(window, cx).is_none());
    });
    assert!(asks(&mut lines).is_none(), "menu opening spawned discovery");
    open(&entity, cx);
    let look = asked(&mut lines);
    entity.update_in(cx, |shell, window, cx| {
        assert!(shell.localsend_showing());
        assert!(shell.modal_card_holds_keyboard(cx));
        assert!(shell.localsend_layer(window, cx).is_some());
        assert_eq!(shell.menu.providers.localsend.model.phase, Phase::Looking);
        shell.localsend_look(cx);
        shell.localsend_look(cx);
    });
    assert_ne!(look, 0);
    assert!(asks(&mut lines).is_none(), "a look was asked twice");
}

#[gpui::test]
fn an_answer_puts_devices_on_the_card_and_enter_sends(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let (entity, cx) = cx.add_window_view(|_, cx| seeded(backend, cx));
    open(&entity, cx);
    feed(cx, &entity, peers(asked(&mut lines), true, "", ""));
    entity.update_in(cx, |shell, _, _| {
        let card = &shell.menu.providers.localsend.model;
        assert_eq!(card.phase, Phase::Ready);
        assert_eq!(card.devices.len(), 1);
        assert_eq!(card.devices[0].label(), "Clean Lemon (10.0.0.7)");
        assert_eq!(card.cursor, 0);
    });
    let request = {
        entity.update_in(cx, |shell, window, cx| {
            assert!(shell.localsend_key(&key("enter"), window, cx));
        });
        next(&mut lines, r#""op":"send""#)
    };
    assert!(request.contains(DEVICE) && request.contains("report.pdf"));
    entity.update_in(cx, |shell, _, _| {
        let card = &shell.menu.providers.localsend.model;
        assert_eq!(card.phase, Phase::Sending);
        assert_ne!(card.request, 0);
    });
}

#[gpui::test]
fn choosing_the_leaf_retires_the_menu_with_one_close(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let (entity, cx) = cx.add_window_view(|_, cx| seeded(backend, cx));
    let capture = entity.update_in(cx, |shell, window, cx| {
        shell.open_menu(0, Some(0), (10., 10.), window, cx);
        shell.menu.captured.clone().unwrap()
    });
    let id = capture.id;
    let chosen = crate::g2::context_menus::join::Chosen {
        captured: capture,
        action: "localsend".into(),
        leaf: String::new(),
        paths: vec![PATH.into()],
        rule_hidden: false,
        claimed: Rc::new(Cell::new(false)),
    };
    entity.update_in(cx, |shell, window, cx| {
        shell.provider_chosen(&chosen, window, cx);
        assert!(shell.localsend_showing());
    });
    let mut closes = 0;
    while let Some(line) = lines() {
        if line.contains(r#""op":"close""#) && line.contains(&format!(r#""id":{id}"#)) {
            closes += 1;
        }
    }
    assert_eq!(closes, 1, "the menu snapshot must close exactly once");
}

#[gpui::test]
fn the_card_keeps_asking_while_it_stands_and_stops_when_it_leaves(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let (entity, cx) = cx.add_window_view(|_, cx| seeded(backend, cx));
    open(&entity, cx);
    let first = asked(&mut lines);
    breathe(cx);
    assert!(
        asks(&mut lines).is_none(),
        "a look in flight was duplicated"
    );
    feed(
        cx,
        &entity,
        peers(
            first,
            false,
            "noPeers",
            "no devices are answering on this network",
        ),
    );
    breathe(cx);
    let again = asked(&mut lines);
    assert_ne!(again, first);
    quiet(&mut lines);
    entity.update_in(cx, |shell, window, cx| {
        shell.localsend_key(&key("escape"), window, cx);
    });
    breathe(cx);
    assert!(asks(&mut lines).is_none(), "a closed card asked again");
}
