//! LocalSend discovery, its sends, the empty and gone picks, and the dead-backend path.
use super::*;
use flea::ui_logic_send_share::localsend::WARM_MS;

const PEER_ID: &str = "ip:192.168.21.23";
const PEERS: &str = r#"{"t":"localsendpeers","id":1,"peers":[{"name":"Clean Lemon","address":"192.168.21.23"}],"reason":""}"#;

#[test]
fn menu_open_asks_peers_and_machines_nothing_runs_before_it() {
    let mut send = ProviderSend::default();
    let wire = Fake::default();
    assert!(wire.lines.borrow().is_empty());
    let actions = send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    assert_eq!(wire.lines.borrow().len(), 1);
    assert!(wire.lines.borrow()[0].contains(r#""op":"peers""#));
    assert!(send.localsend_checking());
    assert!(send.taildrop_refreshing());
    let run = actions.iter().find_map(|action| match action {
        Action::Run(RunKind::TaildropStatus(_), argv) => Some(argv.clone()),
        _ => None,
    });
    assert_eq!(
        run.expect("a status run").join(" "),
        "timeout --signal=KILL 15 /usr/bin/tailscale status --json"
    );
}
#[test]
fn discovery_rests_warm_but_taildrop_asks_every_open() {
    let mut send = ProviderSend::default();
    let wire = Fake::default();
    let i18n = english();
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 1000);
    send.line(r#"{"t":"localsendpeers","id":1,"peers":[],"reason":"no devices are answering on this network"}"#, &i18n, 1000);
    assert!(!send.localsend_checking());
    wire.lines.borrow_mut().clear();
    let actions = send.menu_opened(&wire, &facts(), Some(&states()), &[], 2000);
    assert!(
        wire.lines.borrow().is_empty(),
        "warm discovery sends nothing"
    );
    assert_eq!(
        status_runs(&actions),
        0,
        "an in-flight status is not asked again, as refresh() returns early"
    );
    let answer = send.taildrop_done(FIRST_RUN, 0, &ready_status(), "", &i18n);
    assert_eq!(
        status_runs(&answer),
        1,
        "a menu opened over the run asks again once it lands"
    );
    send.taildrop_done(FIRST_RUN + 1, 0, &ready_status(), "", &i18n);
    send.menu_closed();
    let actions = send.menu_opened(&wire, &facts(), Some(&states()), &[], 3000);
    assert_eq!(
        status_runs(&actions),
        1,
        "every open asks the machines again"
    );
}
#[test]
fn a_stale_peer_reply_is_dropped_and_the_matching_one_lands() {
    let mut send = ProviderSend::default();
    let wire = Fake::default();
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    let i18n = english();
    send.line(r#"{"t":"localsendpeers","id":9,"peers":[{"name":"Ghost","address":"10.0.0.9"}],"reason":""}"#, &i18n, 0);
    assert!(send.peers_for(Role::LocalSend).is_empty());
    assert!(send.localsend_checking());
    send.line(
        r#"{"t":"localsendpeers","id":1,"peers":[{"name":"Clean Lemon","address":"192.168.21.23"}],"reason":""}"#,
        &i18n,
        50,
    );
    let peers = send.peers_for(Role::LocalSend);
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].id, "ip:192.168.21.23");
    assert_eq!(peers[0].label, "Clean Lemon");
    assert!(!send.localsend_checking());
}
// r1-4: mn1's refresh::Live reads the answered-once state, which must survive a reopen that asks again.
#[test]
fn an_answered_localsend_stays_answered_while_a_reopen_reads_again() {
    let mut send = ProviderSend::default();
    let wire = Fake::default();
    let i18n = english();
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    assert!(
        !send.localsend_answered(),
        "nothing answered before the first reply"
    );
    send.line(r#"{"t":"localsendpeers","id":1,"peers":[],"reason":"no devices are answering on this network"}"#, &i18n, 0);
    assert!(send.localsend_answered());
    send.menu_closed();
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 20_000);
    assert!(
        send.localsend_checking(),
        "the warm window ended, so the list is read again"
    );
    assert!(
        send.localsend_answered(),
        "one answer exists, so the row is not dimmed while it is read"
    );
    send.line(
        r#"{"t":"localsendpeers","id":2,"peers":[],"reason":""}"#,
        &i18n,
        20_000,
    );
    assert!(!send.localsend_checking());
}
#[test]
fn a_scoped_refresh_forgets_discovery_when_localsend_is_uninstalled() {
    let mut send = ProviderSend::default();
    let wire = Fake::default();
    let i18n = english();
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    send.line(PEERS, &i18n, 0);
    assert!(send.localsend_answered());
    send.menu_opened(&wire, &facts(), Some(&states()), &[], WARM_MS + 1);
    assert!(send.localsend_checking());
    let mut gone = facts();
    gone.localsend_command = String::new();
    send.menu_refresh(
        &wire,
        &gone,
        Some(&states()),
        &[],
        WARM_MS + 2,
        Some(Role::Tailscale),
    );
    assert!(!send.localsend_checking());
    assert!(!send.localsend_answered());
    assert!(send.peers_for(Role::LocalSend).is_empty());
    send.line(&PEERS.replace(r#""id":1"#, r#""id":2"#), &i18n, WARM_MS + 3);
    assert!(!send.localsend_answered());
}

#[test]
fn a_stale_localsend_pick_never_reaches_the_backend() {
    let mut send = ProviderSend::default();
    let wire = Fake::default();
    let i18n = english();
    let paths = ["/files/a.txt".into()];
    let message = "That menu is out of date. Reopen it.";
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    for peer in ["Clean Lemon", PEER_ID] {
        assert_eq!(
            send.send_localsend(&wire, peer, &paths, &i18n),
            vec![Action::Say(message.into(), true)]
        );
    }
    assert_eq!(wire.lines.borrow().len(), 1);
    assert_eq!(send.live_sends(), 0);
}

#[test]
fn a_localsend_send_says_its_dispatch_once_then_its_verdict_once() {
    let mut send = ProviderSend::default();
    let wire = Fake::default();
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    let i18n = english();
    send.line(PEERS, &i18n, 0);
    let paths = vec!["/home/gm/a file.txt".to_string()];
    let actions = send.send_localsend(&wire, PEER_ID, &paths, &i18n);
    assert_eq!(
        actions,
        vec![Action::Say(
            "Sending a file.txt to Clean Lemon with LocalSend".into(),
            false
        )]
    );
    assert!(wire.lines.borrow()[1].contains(r#""op":"send""#));
    let said = send.line(
        r#"{"t":"localsendsent","id":2,"ok":true,"reason":""}"#,
        &i18n,
        0,
    );
    assert_eq!(
        said,
        vec![Action::Say(
            "LocalSend finished the transfer.".into(),
            false
        )]
    );
    assert!(send
        .line(
            r#"{"t":"localsendsent","id":2,"ok":false,"reason":"late"}"#,
            &i18n,
            0
        )
        .is_empty());
    assert!(send
        .line(
            r#"{"t":"localsendsent","id":99,"ok":true,"reason":""}"#,
            &i18n,
            0
        )
        .is_empty());
}
// r1-12: a finished send keeps no paths, so a 1,204-file transfer is not held for the window's life.
#[test]
fn a_finished_localsend_send_leaves_the_live_list() {
    let mut send = ProviderSend::default();
    let wire = Fake::default();
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    let i18n = english();
    send.line(PEERS, &i18n, 0);
    send.send_localsend(&wire, PEER_ID, &["/home/gm/a.txt".to_string()], &i18n);
    assert_eq!(send.live_sends(), 1);
    send.line(
        r#"{"t":"localsendsent","id":2,"ok":true,"reason":""}"#,
        &i18n,
        0,
    );
    assert_eq!(send.live_sends(), 0, "a finished send keeps no paths");
}
#[test]
fn an_empty_pick_and_a_dead_wire_each_say_their_sentence() {
    let mut send = ProviderSend::default();
    let wire = Fake::default();
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    let i18n = english();
    send.line(PEERS, &i18n, 0);
    assert_eq!(
        send.send_localsend(&wire, PEER_ID, &[], &i18n),
        vec![Action::Say("There is nothing to send.".into(), true)]
    );
    *wire.dead.borrow_mut() = true;
    let actions = send.send_localsend(&wire, PEER_ID, &["/home/gm/a.txt".to_string()], &i18n);
    assert!(
        actions.is_empty(),
        "a dead wire is the host's lost-backend path, never a missing CLI"
    );
}
// The provider's own reason words a gone CLI; without one the catalog sentence names the CLI.
#[test]
fn a_gone_localsend_cli_says_why_it_left() {
    let i18n = english();
    let paths = ["/home/gm/a.txt".to_string()];
    let mut gone = facts();
    gone.localsend_command = String::new();
    let mut send = ProviderSend::default();
    send.menu_opened(&Fake::default(), &gone, Some(&states()), &[], 0);
    assert_eq!(
        send.send_localsend(&Fake::default(), "Clean Lemon", &paths, &i18n),
        vec![Action::Say(
            "localsend-cli is no longer installed.".into(),
            true
        )]
    );
    gone.localsend_reason = "localsend-cli is not installed.".into();
    let mut send = ProviderSend::default();
    send.menu_opened(&Fake::default(), &gone, Some(&states()), &[], 0);
    assert_eq!(
        send.send_localsend(&Fake::default(), "Clean Lemon", &paths, &i18n),
        vec![Action::Say(
            "LocalSend \u{b7} localsend-cli is not installed.".into(),
            true
        )]
    );
}
// r2-4: LocalSend.qml send() refuses an empty peer and LocalSend.js words it with missing().
#[test]
fn r2_e_an_empty_localsend_peer_writes_nothing() {
    let (mut send, wire, i18n) = (ProviderSend::default(), Fake::default(), english());
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    let before = wire.lines.borrow().len();
    let actions = send.send_localsend(&wire, "", &["/home/gm/a.txt".to_string()], &i18n);
    assert_eq!(
        wire.lines.borrow().len(),
        before,
        "an empty peer was queued; said {actions:?}"
    );
    assert_eq!(
        actions,
        vec![Action::Say(
            "localsend-cli is no longer installed.".into(),
            true
        )]
    );
}

#[test]
fn a_dead_backend_ends_discovery_and_loses_live_sends() {
    let mut send = ProviderSend::default();
    let wire = Fake::default();
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    let i18n = english();
    send.line(PEERS, &i18n, 0);
    send.menu_opened(&wire, &facts(), Some(&states()), &[], WARM_MS + 1);
    assert!(send.localsend_checking());
    send.send_localsend(&wire, PEER_ID, &["/home/gm/a.txt".to_string()], &i18n);
    assert_eq!(send.live_sends(), 1);
    send.backend_dead();
    assert!(!send.localsend_checking());
    assert_eq!(
        send.live_sends(),
        0,
        "the lost send is pruned with its backend"
    );
    assert!(send
        .line(
            r#"{"t":"localsendsent","id":3,"ok":true,"reason":""}"#,
            &i18n,
            0
        )
        .is_empty());
}

#[test]
fn retryable_errors_coalesce_and_reopen_immediately() {
    let i18n = english();
    for code in ["appOpen", "failed", "noPeers", ""] {
        let mut sender = ProviderSend::default();
        let wire = Fake::default();
        let open = |sender: &mut ProviderSend, at| {
            sender.menu_opened(&wire, &facts(), Some(&states()), &[], at);
        };
        open(&mut sender, 0);
        sender.menu_closed();
        open(&mut sender, 1);
        sender.menu_closed();
        open(&mut sender, 2);
        assert_eq!(wire.lines.borrow().len(), 1, "{code}");
        sender.line(
            &format!(r#"{{"t":"localsendpeers","id":1,"peers":[],"code":"{code}","reason":""}}"#),
            &i18n,
            3,
        );
        sender.localsend_followup(&wire, 3);
        sender.localsend_followup(&wire, 4);
        let retryable = matches!(code, "appOpen" | "failed");
        assert_eq!(
            wire.lines.borrow().len(),
            if retryable { 2 } else { 1 },
            "{code}"
        );
        assert_eq!(sender.localsend_checking(), retryable);
    }
}

#[test]
fn a_reopen_holds_the_last_peers_and_their_distinct_addresses() {
    let mut sender = ProviderSend::default();
    let wire = Fake::default();
    let i18n = english();
    sender.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    sender.line(
        r#"{"t":"localsendpeers","id":1,"peers":[{"name":"Twin","address":"192.0.2.7"},{"name":"Twin","address":"192.0.2.8"}],"code":""}"#,
        &i18n,
        0,
    );
    let peers = sender.peers_for(Role::LocalSend);
    assert_eq!(
        peers
            .iter()
            .map(|peer| peer.label.as_str())
            .collect::<Vec<_>>(),
        ["Twin (192.0.2.7)", "Twin (192.0.2.8)"]
    );
    sender.menu_closed();
    sender.menu_opened(&wire, &facts(), Some(&states()), &[], WARM_MS - 1);
    assert_eq!(wire.lines.borrow().len(), 1);
    assert!(!sender.localsend_checking());
    assert_eq!(sender.peers_for(Role::LocalSend), peers);
    sender.menu_closed();
    sender.menu_opened(&wire, &facts(), Some(&states()), &[], WARM_MS + 1);
    assert_eq!(wire.lines.borrow().len(), 2);
    assert!(sender.localsend_checking());
    assert_eq!(sender.peers_for(Role::LocalSend), peers);
    sender.send_localsend(&wire, &peers[1].id, &["/files/photo.jpg".into()], &i18n);
    let lines = wire.lines.borrow();
    assert!(lines
        .last()
        .unwrap()
        .contains(r#""peer":"Twin","address":"192.0.2.8""#));
}

#[test]
fn a_finished_retryable_discovery_reopens_now() {
    let i18n = english();
    for code in ["appOpen", "failed"] {
        let mut sender = ProviderSend::default();
        let wire = Fake::default();
        sender.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
        sender.menu_closed();
        sender.line(
            &format!(r#"{{"t":"localsendpeers","id":1,"peers":[],"code":"{code}","reason":"unavailable"}}"#),
            &i18n,
            50,
        );
        assert_eq!(wire.lines.borrow().len(), 1);
        sender.menu_opened(&wire, &facts(), Some(&states()), &[], 51);
        assert_eq!(
            wire.lines.borrow().len(),
            2,
            "{code} should retry before the warm window"
        );
    }
}
