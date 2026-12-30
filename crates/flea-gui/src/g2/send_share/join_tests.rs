//! The provider join through the live window: two pane backends with overlapping request ids.
use crate::{
    backend::{Backend, Event as BackendEvent},
    g2::context_menus::join::{Captured, Chosen},
    state::{tests::shell_with, Shell},
    window::pane::PaneHost,
};
use flea::protocol::{Reply, RowFacts};
use flea::ui_logic_send_share::providers::Role;
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{cell::Cell, rc::Rc};

#[path = "activation_tests.rs"]
mod activation_tests;
#[path = "provider_state_tests.rs"]
mod state_tests;

fn right(shell: &Shell, backend: Backend) -> PaneHost {
    let mut host = PaneHost::new("/right".into(), None, 620., &shell.locale);
    host.backend = Some(backend);
    host.pane
        .receive(Reply::Listed {
            path: "/right".into(),
            total: 8,
        })
        .unwrap();
    host.pane
        .receive(Reply::Rows {
            start: 0,
            rows: vec![RowFacts::default(); 8],
            listing: 2,
        })
        .unwrap();
    host
}

fn drain(receive: &mut impl FnMut() -> Option<String>) -> Vec<String> {
    std::iter::from_fn(receive).collect()
}

fn with(lines: &[String], needle: &str) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.contains(needle))
        .cloned()
        .collect()
}

fn facts(id: u64) -> String {
    format!(
        r#"{{"t":"formats","id":{id},"archive":[],"providers":{{"localsend":{{"installed":true,"command":"/usr/bin/localsend-cli","reason":""}}}}}}"#
    )
}

fn peers(id: u64, name: &str) -> String {
    format!(
        r#"{{"t":"localsendpeers","id":{id},"peers":[{{"name":"{name}","address":"10.0.0.2"}}],"reason":""}}"#
    )
}

fn feed(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, line: &str) {
    shell.update_in(cx, |shell, window, cx| {
        shell.receive(side, BackendEvent::Producer(line.into()), window, cx)
    });
}

// Opens the file menu on one side and answers its facts ask; returns the menu's capture.
fn open(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    side: usize,
    receive: &mut impl FnMut() -> Option<String>,
) -> Captured {
    open_at(shell, cx, side, 0, receive)
}

fn open_at(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    side: usize,
    row: usize,
    receive: &mut impl FnMut() -> Option<String>,
) -> Captured {
    shell.update_in(cx, |shell, window, cx| {
        shell.follow_plugins(window, cx);
        let host = shell.plugins.host.clone().unwrap();
        host.update(cx, |host, _| {
            if host.plugins.is_empty() {
                host.plugins = flea::ui_logic_plugin_settings::builtin::manifests()
                    .into_iter()
                    .map(
                        |(manifest, enabled)| flea::ui_logic_plugin_settings::wire::Plugin {
                            manifest,
                            enabled,
                            source: flea::ui_logic_plugin_settings::wire::Source::Builtin,
                            failure: None,
                            identity: String::new(),
                            mark_path: String::new(),
                            settings: Vec::new(),
                            shelf: None,
                        },
                    )
                    .collect();
            }
        });
        shell.open_menu(side, Some(row), (10., 10.), window, cx)
    });
    let asked = with(&drain(receive), "\"c\":\"formats\"");
    assert_eq!(
        asked.len(),
        1,
        "a file menu asks its own backend for the providers facts once"
    );
    let id = flea::json::field_usize(&asked[0], "id").unwrap() as u64;
    let captured = shell
        .read_with(cx, |shell, _| shell.menu.captured.clone())
        .expect("menu captured");
    assert_eq!((captured.side, captured.id), (side, id));
    // A facts answer for another menu is not this one's and starts nothing.
    feed(shell, cx, side, &facts(id + 99));
    assert!(
        with(&drain(receive), "\"c\":\"localsend\"").is_empty(),
        "a stale facts reply started discovery"
    );
    feed(shell, cx, side, &facts(id));
    captured
}

fn peer_names(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) -> Vec<String> {
    shell.read_with(cx, |shell, _| {
        shell.menu.providers.sides[side]
            .peers_for(Role::LocalSend)
            .into_iter()
            .map(|peer| peer.label)
            .collect()
    })
}

#[gpui::test]
fn a_waiting_localsend_discovery_retries_only_while_the_menu_is_open(cx: &mut TestAppContext) {
    for close in [false, true] {
        let (left, mut lines) = Backend::test_lines();
        let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(left, cx));
        open(&shell, &mut cx, 0, &mut lines);
        assert_eq!(with(&drain(&mut lines), r#""op":"peers""#).len(), 1);
        open(&shell, &mut cx, 0, &mut lines);
        assert!(with(&drain(&mut lines), r#""op":"peers""#).is_empty());
        if close {
            shell.update_in(&mut cx, |shell, window, cx| shell.retire_menu(window, cx));
        }

        feed(
            &shell,
            &mut cx,
            0,
            r#"{"t":"localsendpeers","id":1,"peers":[],"code":"appOpen","reason":"unavailable"}"#,
        );
        let asks = with(&drain(&mut lines), r#""op":"peers""#);
        if close {
            assert!(asks.is_empty());
        } else {
            assert_eq!(
                asks,
                [r#"{"c":"localsend","op":"peers","peer":"","paths":[],"id":2}"#]
            );
        }
        assert_eq!(
            shell.read_with(&cx, |shell, _| shell.menu.providers.sides[0]
                .localsend_checking()),
            !close
        );
    }
}

#[gpui::test]
fn m9_integ_two_provider_backends_cannot_consume_each_others_reply(cx: &mut TestAppContext) {
    let (left, mut left_lines) = Backend::test_lines();
    let (other, mut right_lines) = Backend::test_lines();
    let (shell, mut cx) = cx.add_window_view(|_, cx| {
        let mut shell = shell_with(left, cx);
        shell.panes[1] = Some(right(&shell, other));
        shell
    });
    let first = open(&shell, &mut cx, 0, &mut left_lines);
    let asked = with(&drain(&mut left_lines), "\"op\":\"peers\"");
    assert_eq!(
        asked,
        vec![r#"{"c":"localsend","op":"peers","peer":"","paths":[],"id":1}"#.to_string()]
    );
    open(&shell, &mut cx, 1, &mut right_lines);
    let asked = with(&drain(&mut right_lines), "\"op\":\"peers\"");
    // Each backend numbers its own requests, so both discovery asks carry id 1.
    assert_eq!(
        asked,
        vec![r#"{"c":"localsend","op":"peers","peer":"","paths":[],"id":1}"#.to_string()]
    );
    assert!(
        drain(&mut left_lines)
            .iter()
            .all(|line| !line.contains("localsend")),
        "side 1's ask reached side 0"
    );

    feed(&shell, &mut cx, 1, &peers(1, "Phone B"));
    assert_eq!(peer_names(&shell, &mut cx, 1), vec!["Phone B".to_string()]);
    assert!(
        peer_names(&shell, &mut cx, 0).is_empty(),
        "side 1's reply landed in side 0's sender"
    );
    assert!(
        shell.read_with(&cx, |shell, _| shell.menu.providers.sides[0]
            .localsend_checking())
    );
    feed(&shell, &mut cx, 0, &peers(1, "Phone A"));
    assert_eq!(peer_names(&shell, &mut cx, 0), vec!["Phone A".to_string()]);
    assert_eq!(peer_names(&shell, &mut cx, 1), vec!["Phone B".to_string()]);
    // A replayed answer after the ask closed changes nothing.
    feed(&shell, &mut cx, 0, &peers(1, "Ghost"));
    assert_eq!(peer_names(&shell, &mut cx, 0), vec!["Phone A".to_string()]);

    // The checked LocalSend row on side 0 writes its send on side 0's pipe only.
    let claimed = Rc::new(Cell::new(false));
    let chosen = Chosen {
        captured: Captured {
            ready: true,
            ..first
        },
        action: "localsend".into(),
        leaf: "ip:10.0.0.2".into(),
        paths: vec!["/files/a.txt".into()],
        rule_hidden: false,
        claimed: Rc::clone(&claimed),
    };
    shell.update_in(&mut cx, |_, _, cx| cx.emit(chosen));
    cx.run_until_parked();
    assert!(claimed.get(), "the provider join claims its row");
    let sent = with(&drain(&mut left_lines), "\"op\":\"send\"");
    assert_eq!(
        sent,
        vec![
            r#"{"c":"localsend","op":"send","peer":"Phone A","address":"10.0.0.2","paths":["/files/a.txt"],"id":2}"#
                .to_string()
        ]
    );
    assert!(with(&drain(&mut right_lines), "\"op\":\"send\"").is_empty());
    let live = |shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize| {
        shell.read_with(cx, |shell, _| shell.menu.providers.sides[side].live_sends())
    };
    assert_eq!(live(&shell, &mut cx, 0), 1);
    // Side 1's verdict for the same id never ends side 0's send.
    feed(
        &shell,
        &mut cx,
        1,
        r#"{"t":"localsendsent","id":2,"ok":true,"reason":""}"#,
    );
    assert_eq!(
        live(&shell, &mut cx, 0),
        1,
        "side 1's verdict ended side 0's send"
    );
    // Side 1's backend dying loses nothing on side 0.
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.receive(1, BackendEvent::Drained, window, cx)
    });
    assert_eq!(live(&shell, &mut cx, 0), 1);
    feed(
        &shell,
        &mut cx,
        0,
        r#"{"t":"localsendsent","id":2,"ok":true,"reason":""}"#,
    );
    assert_eq!(
        live(&shell, &mut cx, 0),
        0,
        "the matching verdict ends the send"
    );
    feed(
        &shell,
        &mut cx,
        0,
        r#"{"t":"localsendsent","id":2,"ok":false,"reason":"late"}"#,
    );
    assert_eq!(live(&shell, &mut cx, 0), 0);
}

#[gpui::test]
fn provider_rows_reach_the_menu_only_while_installed_and_their_plugin_is_on(
    cx: &mut TestAppContext,
) {
    let (left, mut lines) = Backend::test_lines();
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(left, cx));
    open(&shell, &mut cx, 0, &mut lines);
    feed(&shell, &mut cx, 0, &peers(1, "Phone A"));
    let context = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let mut context = flea::ui_logic_context_menus::build::Context::default();
            shell.provider_context(0, "/files", &mut context);
            context
        })
    };
    let shown = context(&shell, &mut cx);
    assert!(shown.localsend_installed);
    assert_eq!(shown.localsend_peers.len(), 1);
    assert!(
        !shown.taildrop_installed && !shown.dropbox_installed,
        "uninstalled providers draw no row"
    );
    // The st2 switch off in ui.json hides the row at the next open, with no discovery ask.
    shell.update_in(&mut cx, |shell, _, _| {
        shell.launch.settings.data =
            flea::jsondoc::parse(r#"{"plugins":{"flea.localsend":{"enabled":false}}}"#).unwrap();
    });
    open(&shell, &mut cx, 0, &mut lines);
    assert!(with(&drain(&mut lines), "\"op\":\"peers\"").is_empty());
    let hidden = context(&shell, &mut cx);
    assert!(!hidden.localsend_installed && hidden.localsend_peers.is_empty());
}

// Backend Taildrop sends report receipt, error and cancel notices through the pane backend wire.
#[gpui::test]
fn taildrop_backend_verdicts_report_receipt_error_and_cancel(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    shell.update_in(&mut cx, |shell, window, cx| {
        let pipe = super::join::Pipe(shell.panes[0].as_ref().and_then(|h| h.backend.as_ref()));
        let cat = shell.locale.catalog.clone();
        let a1 = shell.menu.providers.sides[0].send_taildrop_direct(
            &pipe,
            "nas.ts.net",
            "nas",
            &["/files/a.txt".into(), "/files/b.txt".into()],
            0,
            &cat,
        );
        let a2 = shell.menu.providers.sides[0].send_taildrop_direct(
            &pipe,
            "nas.ts.net",
            "nas",
            &["/files/c.txt".into()],
            0,
            &cat,
        );
        shell.provider_actions(0, a1, window, cx);
        shell.provider_actions(0, a2, window, cx);
    });
    let sent = with(&drain(&mut lines), "\"c\":\"taildrop\"");
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[0].contains(r#""paths":["/files/a.txt","/files/b.txt"]"#));
    feed(
        &shell,
        &mut cx,
        0,
        r#"{"t":"taildropsent","id":1,"ok":true,"cancelled":false,"reason":""}"#,
    );
    let status = shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().status.to_string());
    assert_eq!(status, "Sent 2 items to nas.");
    feed(
        &shell,
        &mut cx,
        0,
        r#"{"t":"taildropsent","id":2,"ok":false,"cancelled":false,"reason":"peer offline"}"#,
    );
    let errors: Vec<String> = shell.update(&mut cx, |s, cx| {
        s.status_messages(cx, |m, _| {
            m.errors().iter().map(|e| e.text.clone()).collect()
        })
    });
    assert_eq!(errors, vec!["Taildrop \u{b7} peer offline"]);
}
