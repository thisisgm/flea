use super::*;

const READY: &str = r#"{"devices":[
    {"id":"later","paired":true,"online":false,"name":"aardvark"},
    {"id":"b","paired":true,"online":true,"name":"Pixel\u001b\u202e 8","ip":"192.168.1.20","type":"phone"},
    {"id":"c","paired":true,"online":true,"name":"mac"},
    {"id":"a","paired":true,"online":true,"name":"mac"},
    {"id":"unknown","paired":false,"online":true,"name":"Ignore"},
    {"id":"bad\u0000","paired":true},
    {"id":"","paired":true}],
    "settings":{"downloadDir":"/home/u/My Downloads"},
    "transfers":[
        {"id":"first","dir":"in","deviceName":"Pixel 8","name":"cat.jpg","path":"/home/u/My Downloads/cat.jpg","state":"done","time":1700000000},
        {"id":"second","dir":"in","name":"new","state":"running","time":1700000020},
        {"id":"discard","dir":"out","name":"never","time":1700000030}]}"#;

#[test]
fn paired_peers_sort_online_first_then_by_folded_name_and_id() {
    let peers = parse_peers(READY);
    assert_eq!(
        peers.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        ["a", "c", "b", "later"]
    );
    assert_eq!(peers[2].label, "Pixel 8");
    assert_eq!(peers[2].device_type, "phone");
    assert_eq!(peers[2].address, "192.168.1.20");
    assert!(!peers[3].online);
    assert!(parse_peers("garbage").is_empty());
}

#[test]
fn reads_the_live_folder_and_incoming_transfers_newest_first() {
    let result = status(READY, 0, "");
    assert_eq!(result.code, "");
    assert!(result.receiving());
    assert_eq!(result.download_dir, "/home/u/My Downloads");
    let [second, first] = result.recent_received.as_slice() else {
        panic!("expected two incoming transfers")
    };
    assert_eq!(second.id, "second");
    assert_eq!(first.device_name, "Pixel 8");
    assert_eq!(first.name, "cat.jpg");
    assert_eq!(first.path, "/home/u/My Downloads/cat.jpg");
    assert_eq!(first.state, "done");
    assert_eq!(first.time, 1700000000);
}

#[test]
fn distinguishes_daemon_errors_from_empty_ready_status() {
    for (error, code) in [
        ("flux-cli: fluxd is off", "off"),
        ("flux-cli: fluxd does not run", "stopped"),
        ("cannot connect to fluxd on /tmp/socket", "stopped"),
        ("another failure", "statusFailed"),
    ] {
        let result = status(READY, 1, error);
        assert_eq!(result.code, code);
        assert!(!result.receiving());
        assert!(result.peers.is_empty());
    }
    for raw in ["not JSON", "[]", "{}", r#"{"devices":false}"#] {
        assert_eq!(status(raw, 0, "").code, "invalid");
    }
    for raw in [
        r#"{"devices":null}"#,
        r#"{"devices":[],"settings":{"downloadDir":"relative"}}"#,
    ] {
        let result = status(raw, 0, "");
        assert_eq!(result.code, "noPeers");
        assert!(result.receiving());
        assert!(result.download_dir.is_empty());
    }
}

#[test]
fn send_uses_one_device_flag_then_the_full_absolute_selection() {
    let selection = [
        "/tmp/file with spaces".into(),
        "/tmp/-named".into(),
        "/tmp/folder/".into(),
    ];
    assert_eq!(
        send_args("dev", &selection).unwrap(),
        [
            "--device=dev",
            "send",
            "/tmp/file with spaces",
            "/tmp/-named",
            "/tmp/folder/"
        ]
    );
    assert!(send_args("dev", &[]).is_none());
    for id in ["", " ", "one\ntwo", "one\0two", "a\u{202e}"] {
        assert!(send_args(id, &selection).is_none());
    }
    for path in ["folder", "--device=other", "--", "", "/bad\0path"] {
        assert!(send_args("dev", &[selection[0].clone(), path.into()]).is_none());
    }
    use crate::bytename::ExactText;
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::OsStr::from_bytes(b"/tmp/invalid\xff").exact_text();
    assert!(send_args("dev", &[path.into_owned()]).is_none());
}
