use super::*;
use crate::i18n::Paths;
use std::path::PathBuf;

fn english() -> I18n {
    let none = PathBuf::from("/nonexistent/flea-airdrop");
    I18n::load(Paths {
        omarchy: none.clone(),
        language_file: none,
        catalogs: Vec::new(),
    })
}

// A supported adapter with the bundled radio service unavailable.
const MINIPC: &str = r#"{"event":"doctor","ready":false,"card":{"phy":"phy0"},"channel":6,"device":"8086:24fd","driver":"iwlwifi","hardware":true,
"issues":["Intel cards start no ad-hoc cell on 5 GHz, so they run on channel 6."],
"missing":[{"id":"backend","say":"The AirDrop radio service is unavailable."}],"mode":"exclusive","station":"wlp2s0","status":"tested"}"#;

#[test]
fn a_card_without_the_daemon_needs_the_service_and_keeps_its_name() {
    let adapter = doctor(MINIPC, 1);
    assert_eq!(adapter.readiness, Readiness::NoService);
    assert_eq!(adapter.card, "Intel 8265");
    assert!(!adapter.ready());
    assert_eq!(
        adapter_value(&adapter, &english()),
        "Intel 8265, needs the AirDrop service (flea-airdropd)"
    );
}

#[test]
fn a_ready_report_works_and_an_unknown_device_names_its_driver() {
    let ready = r#"{"event":"doctor","ready":true,"device":"8086:2725","driver":"iwlwifi","hardware":true,"status":"tested","missing":[]}"#;
    let adapter = doctor(ready, 0);
    assert!(adapter.ready());
    assert_eq!(
        adapter_value(&adapter, &english()),
        "Intel AX210, works with AirDrop"
    );
    let unknown = r#"{"event":"doctor","ready":true,"device":"1234:5678","driver":"mt7915e","hardware":true,"status":"tested","missing":[]}"#;
    assert_eq!(doctor(unknown, 0).card, "mt7915e");
    // A report with nothing missing but a failing exit is not trusted as ready.
    assert_eq!(doctor(ready, 1).readiness, Readiness::NotReady);
}

#[test]
fn broken_untested_cardless_and_unreadable_reports_each_say_why() {
    let broken = r#"{"event":"doctor","ready":true,"device":"8086:24fd","driver":"iwlwifi","hardware":true,"status":"broken","missing":[]}"#;
    assert_eq!(doctor(broken, 0).readiness, Readiness::Broken);
    let untested = r#"{"event":"doctor","ready":true,"device":"aaaa:bbbb","driver":"x","hardware":true,"status":"untested","missing":[{"id":"radio","say":"allow_untested"}]}"#;
    assert_eq!(doctor(untested, 1).readiness, Readiness::Untested);
    assert_eq!(
        doctor(
            r#"{"event":"doctor","ready":false,"hardware":false,"missing":[{"id":"hardware","say":"no card"}]}"#,
            1
        )
        .readiness,
        Readiness::NoCard
    );
    let channel = r#"{"event":"doctor","ready":true,"device":"14c3:0717","hardware":true,"status":"tested","missing":[{"id":"radio","say":"channel 36"}]}"#;
    assert_eq!(doctor(channel, 1).readiness, Readiness::NotReady);
    assert_eq!(doctor("", 137).readiness, Readiness::NotReady);
    assert_eq!(doctor("not json", 2).readiness, Readiness::NotReady);
    let i18n = english();
    assert_eq!(
        adapter_value(&doctor(broken, 0), &i18n),
        "Intel 8265, cannot do AirDrop"
    );
    assert_eq!(
        adapter_value(
            &Adapter {
                readiness: Readiness::Missing,
                card: String::new()
            },
            &i18n
        ),
        "Bundled flea-airdrop executable is missing"
    );
}

#[test]
fn browse_reads_ndjson_and_binds_the_device_handle() {
    let peer = browse_line(r#"{"event":"peer","id":"03:C2:03:44:55:66","name":"Ben \"B\"","model":"iPad13,1","phone":false}"#).unwrap();
    assert_eq!(peer.id, "03:c2:03:44:55:66");
    assert_eq!(peer.name, "Ben \"B\"");
    assert!(peer.phone);
    assert!(browse_line(r#"{"event":"peer","id":"3a9f0c2be41d","name":"MacBook"}"#).is_none());
    assert!(browse_line(r#"{"event":"peer","id":"03:c2:03:44:55:66","name":""}"#).is_none());
    for invalid in [
        "86:08:04:8a:2b:f4:00",
        "86-08-04-8a-2b-f4",
        "86:08:04:8a:2b:g4",
    ] {
        assert!(!is_peer(invalid));
    }
}

#[test]
fn structured_progress_and_radio_events_ignore_unrelated_lines() {
    assert_eq!(
        progress(r#"{"event":"progress","bytes":1048576,"total_bytes":2400000}"#),
        Some((1048576, 2400000))
    );
    assert_eq!(
        progress(r#"{"event":"progress","bytes":-1,"total_bytes":12}"#),
        None
    );
    assert!(!radio_is_up(r#"{"event":"peer","ready":true}"#));
    assert!(radio_is_up(r#"{"event":"ready","interface":"awdl0"}"#));
    assert_eq!(radio_end(RADIO_EXPIRED).as_deref(), Some("expired"));
    assert_eq!(
        failure(r#"{"event":"failed","code":"no_peer","reason":"No receiver"}"#),
        Some(("no_peer".into(), "No receiver".into()))
    );
}

#[test]
fn helpers_use_json_and_preserve_argument_boundaries() {
    assert_eq!(
        query_argv(PROGRAM, &["doctor"]),
        [
            "timeout",
            "--signal=KILL",
            "10",
            PROGRAM,
            "doctor",
            "--json"
        ]
    );
    assert_eq!(
        query_argv(PROGRAM, &["receive", "stop"]),
        [
            "timeout",
            "--signal=KILL",
            "40",
            PROGRAM,
            "receive",
            "stop",
            "--json"
        ]
    );
    assert_eq!(
        radio_argv(PROGRAM),
        [PROGRAM, "radio", "up", "--json", "--for", "600"]
    );
    assert_eq!(
        receive_argv(PROGRAM, "/home/u/Downloads", Some("contacts")),
        [
            "timeout",
            "--kill-after=35",
            "600",
            PROGRAM,
            "receive",
            "--json",
            "--dir",
            "/home/u/Downloads",
            "--audience",
            "contacts"
        ]
    );
    assert!(!receive_argv(PROGRAM, "/d", None)
        .iter()
        .any(|arg| arg == "--audience"));
    assert_eq!(
        browse_argv(PROGRAM),
        [PROGRAM, "browse", "--json", "--seconds", "30"]
    );
    let files = vec!["/a/-x.png".into(), "/a/b c.txt".into()];
    assert_eq!(
        send_argv(PROGRAM, "86:08:04:8a:2b:f4", &files),
        [
            PROGRAM,
            "send",
            "--json",
            "--to",
            "86:08:04:8a:2b:f4",
            "--",
            "/a/-x.png",
            "/a/b c.txt"
        ]
    );
}

#[test]
fn status_reads_an_active_radio_apart_from_receiving() {
    let read = |radio: &str, receiving: bool| {
        let line = format!(r#"{{"event":"status",{radio}"receiving":{receiving}}}"#);
        status(&line).map(|status| (status.radio_on, status.receiving))
    };
    let native = r#""backend":"native","radio":"on","#;
    assert_eq!(read(native, false), Some((true, false)));
    assert_eq!(read(native, true), Some((true, true)));
    assert_eq!(read(r#""radio":"on","#, false), Some((true, false)));
    assert_eq!(read(r#""radio":"off","#, false), Some((false, false)));
    assert_eq!(
        read("", true),
        Some((false, true)),
        "the receiver-only status"
    );
    // Its lease can be this window's own browse, gone a moment later.
    let userspace = r#""backend":"userspace","radio":"on","#;
    assert_eq!(read(userspace, false), Some((false, false)));
}

#[test]
fn framing_skips_overlong_records_and_resumes_at_the_next_event() {
    let mut seen = Vec::new();
    lines(&b"oversize\nOK\nend"[..], 3, |line| {
        seen.push(line.to_string())
    });
    assert_eq!(seen, ["OK", "end"]);
}

#[test]
fn the_send_request_and_its_answer_round_trip_and_each_answer_has_its_sentence() {
    let line = send_line(
        3,
        "86:08:04:8a:2b:f4",
        "Jane's \"iPhone\"",
        &["/a/b c.png".to_string()],
        0,
    );
    assert_eq!(
        line,
        r#"{"c":"airdrop","op":"send","id":3,"peer":"86:08:04:8a:2b:f4","name":"Jane's \"iPhone\"","paths":["/a/b c.png"]}"#
    );
    let answer = r#"{"t":"airdropsent","id":3,"ok":false,"code":"failed","reason":"timed out"}"#;
    assert_eq!(
        sent(answer),
        Some((3, "failed".to_string(), "timed out".to_string()))
    );
    assert_eq!(sent(r#"{"t":"localsendsent","id":3,"ok":true}"#), None);
    assert_eq!(sent("garbage"), None);
    let i18n = english();
    assert_eq!(
        sent_said(&i18n, "Jane's iPhone", "delivered", "").as_deref(),
        Some("AirDrop finished the transfer.")
    );
    assert_eq!(
        sent_said(&i18n, "Jane's iPhone", "declined", "").as_deref(),
        Some("Jane's iPhone declined the files.")
    );
    assert_eq!(
        sent_said(&i18n, "x", "failed", "timed out").as_deref(),
        Some("AirDrop · timed out")
    );
    assert_eq!(
        sent_said(&i18n, "x", "failed", "").as_deref(),
        Some("AirDrop could not finish the transfer.")
    );
    assert_eq!(
        sent_said(&i18n, "x", "missing", "").as_deref(),
        Some("AirDrop \u{b7} Bundled flea-airdrop executable is missing")
    );
    assert_eq!(
        sent_said(&i18n, "x", "stale", "changed").as_deref(),
        Some("That menu is out of date. Reopen it.")
    );
    assert_eq!(sent_said(&i18n, "x", "cancelled", ""), None);
    assert_eq!(
        sending(&i18n, "Mac", &["/a/b.png".to_string()]),
        "Sending b.png to Mac with AirDrop"
    );
    assert_eq!(
        radio_failed(&i18n, "the radio is busy"),
        "AirDrop · the radio is busy"
    );
    assert_eq!(radio_failed(&i18n, ""), "AirDrop could not turn on.");
}

#[test]
fn resolve_finds_sibling_and_legacy_standalone_share_fallback() {
    use crate::backend::testdir::TestDir;
    use std::os::unix::fs::{symlink, PermissionsExt};

    let dir = TestDir::new("airdrop-resolve");
    dir.dir("share/flea/versions/0.6.0/bin");
    dir.dir("share/flea/versions/0.6.0/share/flea");
    let exe = dir.executable("share/flea/versions/0.6.0/bin/flea", b"#!/bin/sh\n", 0o755);
    let legacy = dir.executable(
        "share/flea/versions/0.6.0/share/flea/flea-airdrop",
        b"#!/bin/sh\n",
        0o755,
    );
    let path_bin = dir.dir("path-bin");
    let from_path = dir.executable("path-bin/flea-airdrop", b"#!/bin/sh\n", 0o755);
    let launcher_dir = dir.dir("local-bin");
    let launcher = launcher_dir.join("flea");
    symlink(&exe, &launcher).unwrap();

    // Missing bin/flea-airdrop falls back to share/flea/flea-airdrop (0.5.2 updater layout), even via symlink.
    assert_eq!(resolve(Some(&exe), Some(path_bin.as_os_str())), Some(legacy.clone()));
    assert_eq!(
        resolve(Some(&launcher), Some(path_bin.as_os_str())),
        Some(legacy.canonicalize().unwrap())
    );

    // A non-executable file in share/flea/ is skipped in favor of PATH.
    std::fs::set_permissions(&legacy, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(resolve(Some(&exe), Some(path_bin.as_os_str())), Some(from_path));

    // Normal bin/flea-airdrop wins over both share/flea/ and PATH.
    std::fs::set_permissions(&legacy, std::fs::Permissions::from_mode(0o755)).unwrap();
    let sibling = dir.executable(
        "share/flea/versions/0.6.0/bin/flea-airdrop",
        b"#!/bin/sh\n",
        0o755,
    );
    assert_eq!(resolve(Some(&exe), Some(path_bin.as_os_str())), Some(sibling));
}
