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
    let peers = status(READY, 0, "").peers;
    assert_eq!(
        peers.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        ["a", "c", "b", "later"]
    );
    assert_eq!(peers[2].label, "Pixel 8");
    assert_eq!(peers[2].device_type, "phone");
    assert!(!peers[3].online);
}

#[test]
fn reads_the_live_folder() {
    let result = status(READY, 0, "");
    assert_eq!(result.code, "");
    assert!(result.running());
    assert_eq!(result.download_dir, "/home/u/My Downloads");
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
        assert!(!result.running());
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
        assert!(result.running());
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

#[test]
fn multi_peer_recipients_show_distinct_codes_and_keep_exact_ids() {
    use crate::ui_logic_context_menus::build::{listing_entries, Context};

    let cleaned = r#"{"devices":[
        {"id":" exact id ","paired":true,"name":"same\u202e"},
        {"id":"other","paired":true,"name":"same"},
        {"id":"empty","paired":true,"name":""},
        {"id":"blank","paired":true,"name":" \u001b"}]}"#;
    for (raw, ids) in [
        (READY, &["a", "c", "b", "later"][..]),
        (cleaned, &[" exact id ", "other", "empty", "blank"][..]),
    ] {
        let context = Context {
            has_row: true,
            row_is_file: true,
            flux_installed: true,
            flux_peers: status(raw, 0, "").peers,
            ..Context::default()
        };
        let row = listing_entries(&context)
            .into_iter()
            .find(|row| row.id == "flux")
            .expect("Flux row");
        let leaves = row.submenu.expect("Flux recipients");
        let mut labels = std::collections::HashSet::new();
        for id in ids {
            let leaf = leaves
                .iter()
                .find(|leaf| leaf.id == *id)
                .expect("recipient");
            let Some(crate::ui_logic_context_menus::Text::Data(label)) = &leaf.label else {
                panic!("recipient needs a device code");
            };
            assert!(label.starts_with('[') && labels.insert(label), "{label}");
            assert_eq!(
                send_args(&leaf.id, &["/tmp/file".into()]).expect("send arguments")[0],
                format!("--device={id}"),
            );
        }
    }
}

#[test]
fn single_recipient_needs_a_code_only_when_the_cleaned_name_is_empty() {
    for (name, expected) in [(r" Phone\u202e ", "Phone"), (r" \u001b ", "[e40c292c]")] {
        let raw = format!(r#"{{"devices":[{{"id":"a","paired":true,"name":"{name}"}}]}}"#);
        let peers = status(&raw, 0, "").peers;
        assert_eq!(peers[0].display_label(), expected);
    }
}

#[test]
fn hash_collisions_are_resolved_in_id_order_even_when_menu_order_changes() {
    for online in [true, false] {
        let raw = format!(
            r#"{{"devices":[
                {{"id":"liquid","paired":true,"online":{online},"name":"A"}},
                {{"id":"costarring","paired":true,"online":{},"name":"Z"}}]}}"#,
            !online
        );
        let peers = status(&raw, 0, "").peers;
        assert_eq!(peers[0].id, if online { "liquid" } else { "costarring" });
        for peer in peers {
            let expected = if peer.id == "costarring" {
                "[5e4daa9d] Z"
            } else {
                "[5e4daa9e] A"
            };
            assert_eq!(peer.display_label(), expected);
        }
    }
}
