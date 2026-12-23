use super::super::builtin;
use super::super::pages::{self, Row, Update};
use super::super::wire::{Plugin, Source};
use super::*;
use crate::i18n::Paths;
use crate::ui_logic_send_share::airdrop::Readiness;
use std::path::PathBuf;

fn english() -> I18n {
    let none = PathBuf::from("/nonexistent/flea-st2-airdrop");
    I18n::load(Paths {
        omarchy: none.clone(),
        language_file: none,
        catalogs: Vec::new(),
    })
}

fn airdrop(enabled: bool) -> Plugin {
    let (manifest, on) = builtin::manifests()
        .into_iter()
        .find(|(m, _)| m.id == builtin::AIRDROP)
        .expect("the AirDrop built-in");
    assert!(!on, "AirDrop ships off");
    Plugin {
        manifest,
        source: Source::Builtin,
        enabled,
        failure: None,
        identity: String::new(),
        mark_path: String::new(),
        settings: Vec::new(),
        shelf: None,
    }
}

fn ready() -> Page {
    Page {
        receiving: false,
        audience: "everyone",
        folder: "/home/u/Downloads".into(),
        shown_as: "minipc".into(),
        adapter: Adapter {
            readiness: Readiness::Ready,
            card: "Intel AX210".into(),
        },
    }
}

// Every visible row as one line, so the board's order and strings read top to bottom.
fn lines(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|row| match row {
            Row::Description { text } => format!("desc {text}"),
            Row::Group { label, switch, .. } => format!("group {label} {switch:?}"),
            Row::Choice {
                label,
                glyph,
                labels,
                selected,
                available,
                ..
            } => {
                format!(
                    "choice {glyph} {label} {} = {selected} {available}",
                    labels.join(" | ")
                )
            }
            Row::Action {
                label,
                glyph,
                value,
                chevron,
                ..
            } => format!("action {glyph} {label} {value} {chevron}"),
            Row::Fact { text, value } => format!("fact {text} {value}").trim_end().to_string(),
            Row::Rule => "rule".into(),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn the_page_draws_the_boards_rows_in_order_and_ends_with_credits() {
    let rows = pages::page_rows_with(&airdrop(true), &Update::Idle, Some(&ready()), &english());
    assert_eq!(
        lines(&rows),
        [
            "desc Share files with iPhones, iPads and Macs nearby.",
            "group AirDrop Some(true)",
            "choice airdrop Receiving Off | Everyone for 10 Minutes | Contacts Only = off true",
            "action download Save received files to Downloads true",
            "group This Computer None",
            "fact Shown as minipc",
            "fact Wi-Fi adapter Intel AX210, works with AirDrop",
            "group Access None",
            "fact Reads the files you send",
            "fact Uses Wi-Fi to reach Apple devices nearby",
            "fact Saves the files you accept to the folder above",
            "group Credits None",
            "fact Built on owly by Tristan (@t4t5) MIT",
            "fact Built on Omdrop by Brent Kearney (@netmojo) MIT",
        ]
    );
}

#[test]
fn receiving_waits_for_the_switch_and_an_able_adapter_and_shows_the_window_in_effect() {
    let off = pages::page_rows_with(&airdrop(false), &Update::Idle, Some(&ready()), &english());
    assert!(lines(&off).contains(
        &"choice airdrop Receiving Off | Everyone for 10 Minutes | Contacts Only = off false"
            .to_string()
    ));
    let unable = Page {
        adapter: Adapter {
            readiness: Readiness::Broken,
            card: "Intel 8265".into(),
        },
        ..ready()
    };
    let rows = lines(&pages::page_rows_with(
        &airdrop(true),
        &Update::Idle,
        Some(&unable),
        &english(),
    ));
    assert!(rows.contains(
        &"choice airdrop Receiving Off | Everyone for 10 Minutes | Contacts Only = off false"
            .to_string()
    ));
    assert!(rows.contains(&"fact Wi-Fi adapter Intel 8265, cannot do AirDrop".to_string()));
    let missing = Page {
        adapter: Adapter {
            readiness: Readiness::Missing,
            card: String::new(),
        },
        ..ready()
    };
    let rows = lines(&pages::page_rows_with(
        &airdrop(true),
        &Update::Idle,
        Some(&missing),
        &english(),
    ));
    assert!(
        rows.contains(&"fact Wi-Fi adapter Bundled flea-airdrop executable is missing".to_string())
    );
    let on = Page {
        receiving: true,
        ..ready()
    };
    let rows = lines(&pages::page_rows_with(
        &airdrop(true),
        &Update::Idle,
        Some(&on),
        &english(),
    ));
    assert!(rows.contains(
        &"choice airdrop Receiving Off | Everyone for 10 Minutes | Contacts Only = everyone true"
            .to_string()
    ));
}

#[test]
fn without_the_windows_facts_or_on_another_plugin_the_generic_page_stands() {
    let plain = lines(&pages::page_rows(&airdrop(true), &Update::Idle, &english()));
    assert!(!plain
        .iter()
        .any(|l| l.contains("Receiving") || l.contains("Credits")));
    let (shelf, _) = builtin::manifests()
        .into_iter()
        .find(|(m, _)| m.id == "flea.localsend")
        .unwrap();
    let other = Plugin {
        manifest: shelf,
        ..airdrop(true)
    };
    let rows = lines(&pages::page_rows_with(
        &other,
        &Update::Idle,
        Some(&ready()),
        &english(),
    ));
    assert!(!rows
        .iter()
        .any(|l| l.contains("Receiving") || l.contains("Credits")));
}

#[test]
fn folder_and_audience_actions_share_the_same_availability() {
    let i18n = english();
    for (enabled, page, expected) in [
        (false, ready(), false),
        (true, Page::default(), false),
        (true, ready(), true),
    ] {
        let rows = rows(&airdrop(enabled), &page, &i18n);
        for id in [FOLDER_ID, RECEIVING_ID] {
            assert_eq!(
                rows.iter().find(|row| row.id() == id).unwrap().focusable(),
                expected
            );
        }
    }
}

#[test]
fn an_airdrop_that_ships_off_names_the_computer_and_settles_its_adapter() {
    let page = Page {
        shown_as: "minipc".into(),
        ..Page::default()
    };
    assert_eq!(page.adapter.readiness, Readiness::Checking);
    let facts = |on| {
        let rows = pages::page_rows_with(&airdrop(on), &Update::Idle, Some(&page), &english());
        let mut lines = lines(&rows);
        lines.retain(|line| line.starts_with("fact Shown") || line.starts_with("fact Wi-Fi"));
        lines
    };
    assert_eq!(
        facts(false),
        ["fact Shown as minipc", "fact Wi-Fi adapter not checked"]
    );
    assert_eq!(
        facts(true),
        [
            "fact Shown as minipc",
            "fact Wi-Fi adapter Checking\u{2026}"
        ]
    );
    // An adapter asked before the switch went off keeps its answer.
    let rows = pages::page_rows_with(&airdrop(false), &Update::Idle, Some(&ready()), &english());
    assert!(lines(&rows).contains(&"fact Wi-Fi adapter Intel AX210, works with AirDrop".into()));
}
