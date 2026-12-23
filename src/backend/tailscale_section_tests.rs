// Each case drives the real reader: a sandboxed tailscale script, or the status document alone.
use super::*;
use crate::backend::testdir::TestDir;
use flea::jsondoc;
use flea::ui_logic_plugin_settings::builtin;

pub(super) const LIMIT: Duration = Duration::from_secs(3);
pub(super) const HEAD: &str = r#""BackendState":"Running","CurrentTailnet":{"MagicDNSEnabled":true},
"Self":{"Online":true,"UserID":7,"CapMap":{"https://tailscale.com/cap/file-sharing":null}}"#;

pub(super) fn plugin(settings: &str) -> Plugin {
    let state = format!(r#"{{"plugins":{{"flea.tailscale":{{"settings":{{{settings}}}}}}}}}"#);
    builtin::plugins(&jsondoc::parse(&state).unwrap())
        .find(|plugin| plugin.manifest.id == builtin::TAILSCALE)
        .unwrap()
}

fn drawn(head: &str, peers: &str, settings: &str) -> Json {
    let settings = Settings::read(&plugin(settings));
    let input = format!("{{{head},\"Peer\":{{{peers}}}}}");
    let machines = peers::machines(&input, settings.offline, &mut || true).unwrap();
    reply(&settings, &machines, false).message
}

fn list<'a>(message: &'a Json, key: &str) -> &'a [Json] {
    message.get(key).and_then(Json::as_array).unwrap()
}

fn column<'a>(message: &'a Json, list_key: &str, key: &str) -> Vec<&'a str> {
    let rows = list(message, list_key).iter();
    rows.map(|row| row.get(key).and_then(Json::as_str).unwrap())
        .collect()
}

// Sample input: node("a", "NAS", "linux", true, "") is one peer entry with its own address.
pub(super) fn node(id: &str, host: &str, os: &str, online: bool, more: &str) -> String {
    format!(
        r#""nodekey:{id}":{{"ID":"n{id}","HostName":"{host}","DNSName":"{}.tail.ts.net.","OS":"{os}","UserID":7,
"TailscaleIPs":["100.64.0.{}","fd7a:115c:a1e0::{}"],"Online":{online}{more}}}"#,
        host.to_lowercase(),
        id.len(),
        id.len(),
    )
}

// No test may reach a real machine: one that only draws the section must never knock.
fn silent(ip: &str, port: u16, _: Duration) -> bool {
    panic!("knocked on {ip}:{port}")
}

#[test]
fn online_machines_alone_are_listed_by_name_and_offline_ones_follow_on_request() {
    let peers = [
        node("a", "zeta", "linux", true, ""),
        node("bb", "Alpha", "linux", true, ""),
        node("ccc", "beta", "linux", false, ""),
        node("dddd", "Able", "linux", false, ""),
    ]
    .join(",");
    let shown = drawn(HEAD, &peers, "");
    assert_eq!(column(&shown, "rows", "label"), ["Alpha", "zeta"]);
    assert_eq!(column(&shown, "rows", "state"), ["on", "on"]);
    assert_eq!(
        column(&shown, "peers", "id"),
        ["nbb", "na"],
        "peers carry the rows' own ids"
    );
    assert!(shown.get("idle").is_none());
    let all = drawn(HEAD, &peers, r#""showOffline":true"#);
    assert_eq!(
        column(&all, "rows", "label"),
        ["Alpha", "zeta", "Able", "beta"]
    );
    assert_eq!(column(&all, "rows", "state"), ["on", "on", "off", "off"]);
    let online: Vec<_> = list(&all, "peers")
        .iter()
        .map(|p| p.get("online").and_then(Json::as_bool))
        .collect();
    assert_eq!(online, [Some(true), Some(true), Some(false), Some(false)]);
}

#[test]
fn a_row_opens_smb_on_windows_and_sftp_elsewhere_until_a_protocol_is_chosen() {
    let peers = [
        node("a", "box", "windows", true, ""),
        node("bb", "mac", "macOS", true, ""),
        node("ccc", "nas", "linux", true, ""),
        node("dddd", "odd", "plan9", true, ""),
    ]
    .join(",");
    let auto = drawn(HEAD, &peers, "");
    assert_eq!(
        column(&auto, "rows", "opens"),
        [
            "smb://box.tail.ts.net/",
            "sftp://mac.tail.ts.net/",
            "sftp://nas.tail.ts.net/",
            "sftp://odd.tail.ts.net/"
        ]
    );
    assert_eq!(
        column(&auto, "rows", "glyph"),
        ["drive", "drive", "server", "server"]
    );
    let sftp = drawn(HEAD, &peers, r#""protocol":"sftp""#);
    assert!(column(&sftp, "rows", "opens")
        .iter()
        .all(|uri| uri.starts_with("sftp://")));
    let smb = drawn(HEAD, &peers, r#""protocol":"smb""#);
    assert!(column(&smb, "rows", "opens")
        .iter()
        .all(|uri| uri.starts_with("smb://")));
    assert_eq!(
        column(&smb, "peers", "sftpUri")[0],
        "sftp://box.tail.ts.net/",
        "both addresses stay offered"
    );
}

#[test]
fn an_address_stands_in_for_a_name_that_does_not_resolve() {
    let off = HEAD.replace(r#""MagicDNSEnabled":true"#, r#""MagicDNSEnabled":false"#);
    let shown = drawn(&off, &node("a", "nas", "linux", true, ""), "");
    assert_eq!(column(&shown, "rows", "opens"), ["sftp://100.64.0.1/"]);
    assert_eq!(
        (
            column(&shown, "peers", "dns")[0],
            column(&shown, "peers", "ip")[0]
        ),
        ("", "100.64.0.1")
    );
    let nameless = r#""k":{"HostName":"nas","DNSName":"","OS":"linux","TailscaleIPs":["100.99.1.2"],"Online":true}"#;
    let shown = drawn(HEAD, nameless, "");
    assert_eq!(column(&shown, "rows", "opens"), ["sftp://100.99.1.2/"]);
    assert_eq!(
        column(&shown, "rows", "id"),
        ["k"],
        "a peer with no ID keeps its map key"
    );
    for bad in ["10.0.0.1", "100.1.2.3", "100.200.1.1", "nonsense"] {
        let peer = nameless.replace("100.99.1.2", bad);
        assert!(
            list(&drawn(HEAD, &peer, ""), "rows").is_empty(),
            "{bad} is no Tailscale address"
        );
    }
}

#[test]
fn machines_that_cannot_serve_files_are_left_out() {
    let peers = [
        node("a", "phone", "iOS", true, ""),
        node("bb", "pixel", "android", true, ""),
        node("ccc", "old", "linux", true, r#","Expired":true"#),
        node("dddd", "visitor", "linux", true, r#","ShareeNode":true"#),
        node(
            "eeeee",
            "exit",
            "linux",
            true,
            r#","DNSName":"se-sto-wg-001.mullvad.ts.net.""#,
        ),
        node("ffffff", "bsd", "freebsd", true, ""),
        node("ggggggg", "living-room", "tvOS", true, ""),
    ]
    .join(",");
    let shown = drawn(HEAD, &peers, r#""showOffline":true"#);
    assert_eq!(column(&shown, "rows", "label"), ["bsd"]);
}

#[test]
fn nothing_is_listed_unless_this_machine_is_running_and_online() {
    let peer = node("a", "nas", "linux", true, "");
    for head in [
        HEAD.replace("Running", "Stopped"),
        HEAD.replace("Running", "NeedsLogin"),
        HEAD.replace(r#""Online":true"#, r#""Online":false"#),
        r#""BackendState":"Running""#.to_owned(),
    ] {
        let shown = drawn(&head, &peer, "");
        assert!(
            list(&shown, "rows").is_empty() && list(&shown, "peers").is_empty(),
            "{head}"
        );
    }
}

#[test]
fn a_username_joins_the_sftp_and_ssh_addresses_only_when_it_is_safe() {
    let peer = node("a", "nas", "linux", true, "");
    let user = |name: &str| drawn(HEAD, &peer, &format!(r#""username":"{name}""#));
    let shown = user("gm+lab");
    assert_eq!(
        column(&shown, "rows", "opens"),
        ["sftp://gm%2Blab@nas.tail.ts.net/"]
    );
    assert_eq!(
        column(&shown, "peers", "sshTarget"),
        ["gm+lab@nas.tail.ts.net"]
    );
    assert_eq!(
        column(&shown, "peers", "smbUri"),
        ["smb://nas.tail.ts.net/"]
    );
    assert_eq!(
        column(&user(" gm "), "peers", "sshTarget"),
        ["gm@nas.tail.ts.net"],
        "a stray space is no part of a login"
    );
    for bad in [
        "",
        " ",
        "a b",
        "a@b",
        "a/b",
        "a:b",
        "a?b",
        "a#b",
        "a\\nb",
        "a\\u0000b",
        "-oProxyCommand=id",
        "$(id)",
        "a;id",
        "a`id`",
    ] {
        assert_eq!(
            column(&user(bad), "rows", "opens"),
            ["sftp://nas.tail.ts.net/"],
            "{bad:?} is ignored"
        );
        assert_eq!(
            column(&user(bad), "peers", "sshTarget"),
            ["nas.tail.ts.net"],
            "{bad:?}"
        );
    }
    assert!(
        networkaddress::valid_login("jos\u{e9}") && !networkaddress::valid_login(&"a".repeat(300))
    );
}

#[test]
fn a_taildrop_target_is_an_online_machine_that_accepts_files() {
    let target = |head: &str, more: &str, online| {
        let shown = drawn(
            head,
            &node("a", "nas", "linux", online, more),
            r#""showOffline":true"#,
        );
        column(&shown, "peers", "taildropTarget")[0].to_owned()
    };
    assert_eq!(
        target(HEAD, "", true),
        "nas.tail.ts.net",
        "the same owner accepts files"
    );
    assert_eq!(
        target(HEAD, r#","TaildropTarget":1"#, true),
        "nas.tail.ts.net"
    );
    assert_eq!(target(HEAD, r#","TaildropTarget":3"#, true), "");
    assert_eq!(
        target(HEAD, r#","NoFileSharingReason":"disabled""#, true),
        ""
    );
    assert_eq!(
        target(HEAD, r#","UserID":8"#, true),
        "",
        "another owner's machine"
    );
    assert_eq!(target(HEAD, "", false), "");
    assert_eq!(target(&HEAD.replace("file-sharing", "other"), "", true), "");
}

#[test]
fn machines_sharing_a_host_name_show_their_own_names() {
    let twin = |id: &str, dns: &str| {
        node(
            id,
            "laptop",
            "linux",
            true,
            &format!(r#","DNSName":"{dns}.tail.ts.net.""#),
        )
    };
    let shown = drawn(
        HEAD,
        &[twin("a", "laptop"), twin("bb", "laptop-1")].join(","),
        "",
    );
    assert_eq!(column(&shown, "rows", "label"), ["laptop", "laptop-1"]);
    let unnamed = drawn(
        HEAD,
        &node(
            "a",
            "localhost",
            "linux",
            true,
            r#","DNSName":"pi.tail.ts.net.""#,
        ),
        "",
    );
    assert_eq!(column(&unnamed, "rows", "label"), ["pi"]);
}

#[test]
fn a_hidden_section_and_a_missing_tailscale_go_idle_without_a_process() {
    let dir = TestDir::new("tailnet-idle");
    let bin = dir.dir("bin");
    let ran = dir.join("ran");
    let hidden = plugin(r#""showInSidebar":false"#);
    dir.script(
        "bin/tailscale",
        &format!("#!/bin/sh\n: > '{}'\n", ran.display()),
    );
    for (plugin, path) in [(&hidden, &bin), (&plugin(""), &dir.dir("empty"))] {
        let message = answer_in(plugin, None, &silent, Some(path), LIMIT).message;
        assert_eq!(message.get("idle").and_then(Json::as_bool), Some(true));
        assert!(list(&message, "rows").is_empty() && list(&message, "peers").is_empty());
    }
    assert!(!ran.exists(), "a hidden section starts nothing");
    answer_in(&plugin(""), None, &silent, Some(&bin), LIMIT);
    assert!(ran.exists(), "a shown one asks");
}

#[test]
fn a_status_that_fails_hangs_or_is_malformed_draws_an_empty_section_that_asks_again() {
    let dir = TestDir::new("tailnet-status");
    let bin = dir.dir("bin");
    let good = format!(
        "{{{HEAD},\"Peer\":{{{}}}}}",
        node("a", "nas", "linux", true, "")
    );
    let status = dir.file("status.json", &good);
    let run = |body: &str, limit| {
        dir.script("bin/tailscale", &format!("#!/bin/sh\n{body}\n"));
        answer_in(&plugin(""), None, &silent, Some(&bin), limit).message
    };
    let cat = format!("exec /bin/cat '{}'", status.display());
    let read = run(&cat, LIMIT);
    assert_eq!(column(&read, "rows", "label"), ["nas"]);
    assert!(read.get("unread").is_none());
    let started = Instant::now();
    for (body, limit) in [
        (format!("{cat}; exit 1").replace("exec ", ""), LIMIT),
        ("echo '{\"BackendState\":'".into(), LIMIT),
        ("exec /usr/bin/head -c 1100000 /dev/zero".into(), LIMIT),
        (
            "/bin/sleep 30 & /bin/sleep 30".into(),
            Duration::from_millis(150),
        ),
    ] {
        let message = run(&body, limit);
        assert!(list(&message, "rows").is_empty(), "{body}");
        assert!(message.get("idle").is_none(), "{body} may answer later");
        let unread = message.get("unread").and_then(Json::as_bool);
        assert_eq!(unread, Some(true), "{body} proves no machine offline");
    }
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the hung group is ended at its limit"
    );
}

#[test]
fn the_plugin_request_reaches_this_reader_and_keeps_the_wire_contract() {
    let message = drawn(HEAD, &node("a", "nas", "linux", true, ""), "");
    let line = flea::ui_logic_plugin_settings::wire::compact(&message);
    let entries =
        flea::ui_logic_rail_places::plugin::parse_section(builtin::TAILSCALE, &line).unwrap();
    assert_eq!(
        (entries[0].label.as_str(), entries[0].uri.as_str()),
        ("nas", "sftp://nas.tail.ts.net/")
    );
    let dir = TestDir::new("tailnet-request");
    let env = crate::backend::plugins_tests::env(&dir);
    let hide = r#"{"c":"plugins","op":"set","id":1,"plugin":"flea.tailscale","key":"showInSidebar","value":false}"#;
    crate::backend::plugins::handle(hide, &env);
    let ask = r#"{"c":"plugins","op":"runtime","id":2,"plugin":"flea.tailscale","request":{"op":"section"}}"#;
    let answer = crate::backend::plugins::handle(ask, &env).join("\n");
    assert!(
        answer.contains(r#""ok":true"#) && answer.contains(r#""idle":true"#),
        "{answer}"
    );
}
