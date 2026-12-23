use super::*;
use flea::{jsondoc, ui_logic_plugin_settings::builtin};

fn answer(peers: &str) -> Json {
    jsondoc::parse(&format!(r#"{{"op":"section","rows":[],"peers":{peers}}}"#)).unwrap()
}

const NAS: &str = r#"[{"id":"n1","label":"nas","dns":"nas.tail.ts.net","ip":"100.64.0.7","ip6":"fd7a:115c:a1e0::7",
"online":true,"taildropTarget":"nas.tail.ts.net","sftpUri":"sftp://nas.tail.ts.net/","smbUri":"smb://nas.tail.ts.net/",
"sshTarget":"nas.tail.ts.net"},{"label":"no id"},7]"#;

#[test]
fn an_answer_keeps_each_machine_by_its_id_and_drops_one_without() {
    let mut tailnet = Tailnet::default();
    assert!(tailnet.heard(1, &answer(NAS)));
    assert_eq!(tailnet.peers.len(), 1);
    let nas = &tailnet.peers["n1"];
    assert_eq!((nas.label.as_str(), nas.online), ("nas", true));
    assert_eq!(nas.sftp, "sftp://nas.tail.ts.net/");
    assert_eq!(nas.taildrop, "nas.tail.ts.net");
    assert!(!tailnet.idle());
    tailnet.clear(1);
    assert!(tailnet.peers.is_empty());
    assert!(!tailnet.heard(1, &answer(NAS)), "an answer from before");
    assert!(tailnet.heard(2, &answer(NAS)));
}

#[test]
fn only_an_online_machine_has_identities_ssh_may_meet_for_the_first_time() {
    let mut nas = Peer {
        dns: "nas.tail.ts.net".into(),
        ip: "100.64.0.7".into(),
        ip6: "fd7a:115c:a1e0::7".into(),
        online: true,
        ..Peer::default()
    };
    assert_eq!(
        nas.identities(),
        [
            "nas.tail.ts.net (100.64.0.7)",
            "nas.tail.ts.net (fd7a:115c:a1e0::7)"
        ]
    );
    for bad in ["fe80::1", "2001:db8::1", "::1"] {
        nas.ip6 = bad.into();
        assert_eq!(nas.identities(), ["nas.tail.ts.net (100.64.0.7)"], "{bad}");
    }
    nas.ip = "192.168.1.9".into();
    assert!(nas.identities().is_empty(), "no address WireGuard proves");
    nas.ip = "100.64.0.7".into();
    nas.dns.clear();
    nas.ip6.clear();
    assert_eq!(nas.identities(), ["100.64.0.7 (100.64.0.7)"]);
    nas.online = false;
    assert!(nas.identities().is_empty());
}

#[test]
fn an_older_answer_never_replaces_a_newer_one() {
    let mut tailnet = Tailnet::default();
    assert!(tailnet.heard(5, &answer("[]")));
    assert!(!tailnet.heard(4, &answer(NAS)));
    assert!(tailnet.peers.is_empty());
}

#[test]
fn an_idle_answer_rests_until_something_wakes_it() {
    let mut tailnet = Tailnet::default();
    let idle = jsondoc::parse(r#"{"op":"section","rows":[],"peers":[],"idle":true}"#).unwrap();
    assert!(tailnet.heard(1, &idle));
    assert!(tailnet.idle());
    let epoch = tailnet.epoch();
    tailnet.wake(3);
    assert!(!tailnet.idle());
    assert_ne!(tailnet.epoch(), epoch);
    for asked in [2, 3] {
        assert!(!tailnet.heard(asked, &idle), "asked before the wake");
        assert!(!tailnet.idle());
    }
    assert!(tailnet.heard(4, &idle));
    assert!(tailnet.idle());
}

#[test]
fn only_a_fresh_answer_that_lists_the_machine_online_proves_it() {
    let sftp = "sftp://nas.tail.ts.net/";
    let nas = answer(NAS);
    let proven = Live::Proven(vec![
        "nas.tail.ts.net (100.64.0.7)".into(),
        "nas.tail.ts.net (fd7a:115c:a1e0::7)".into(),
    ]);
    assert_eq!(live(Some(&nas), "n1", sftp), proven);
    assert_eq!(live(Some(&nas), "n2", sftp), Live::Offline);
    let off = answer(&NAS.replace(r#""online":true"#, r#""online":false"#));
    assert_eq!(live(Some(&off), "n1", sftp), Live::Offline);
    assert_eq!(live(Some(&answer("[]")), "n1", sftp), Live::Offline);
    let other = "sftp://gm@nas.tail.ts.net/";
    assert_eq!(live(Some(&nas), "n1", other), Live::Unproven);
    for text in [
        r#"{"op":"section","rows":[],"peers":[],"idle":true}"#,
        r#"{"op":"section","rows":[],"peers":[],"unread":true}"#,
        r#"{"op":"error","message":"no"}"#,
    ] {
        let answer = jsondoc::parse(text).unwrap();
        assert_eq!(live(Some(&answer), "n1", sftp), Live::Unproven, "{text}");
    }
    assert_eq!(live(None, "n1", sftp), Live::Unproven);
}

#[test]
fn the_section_is_wanted_only_when_it_is_on_shown_and_installed() {
    let plugins = |state: &str| -> Vec<Plugin> {
        builtin::plugins(&jsondoc::parse(state).unwrap()).collect()
    };
    assert!(wanted(&plugins("{}"), || true));
    assert!(!wanted(&plugins("{}"), || false));
    let off = r#"{"plugins":{"flea.tailscale":{"enabled":false}}}"#;
    assert!(!wanted(&plugins(off), || true));
    let hidden = r#"{"plugins":{"flea.tailscale":{"settings":{"showInSidebar":false}}}}"#;
    assert!(!wanted(&plugins(hidden), || true));
}
