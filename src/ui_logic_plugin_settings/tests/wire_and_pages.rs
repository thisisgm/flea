use super::*;

#[test]
fn st2_a_listing_and_an_outcome_survive_the_wire() {
    let mut plugins = builtins(&jsondoc::parse(r#"{"shelf":{"recent":5,"rail":"left"}}"#).unwrap());
    plugins[0].shelf.as_mut().unwrap().pins =
        shelf::pinned(r#"{"items":[{"path":"/home/gm/Invoices","folder":true,"pinned":true}]}"#);
    plugins.push(checksums(
        true,
        Some(Invalid::new("start", "bin/flea-checksums")),
    ));
    let listing = Listing { id: 7, plugins };
    let line = wire::listing_line(&listing);
    assert!(!line.contains('\n'), "one wire line");
    let Ok(Reply::Listing(back)) = wire::parse(&line) else {
        panic!("{line}")
    };
    assert_eq!(back.id, 7);
    assert_eq!(back.plugins.len(), listing.plugins.len());
    assert_eq!(
        back.plugins[4].manifest.schema,
        listing.plugins[4].manifest.schema
    );
    let added = back.plugins.last().unwrap();
    assert_eq!(
        added.manifest.schema,
        listing.plugins.last().unwrap().manifest.schema
    );
    assert_eq!(
        added.failure,
        Some(Invalid::new("start", "bin/flea-checksums"))
    );
    assert_eq!(back.plugins[0].shelf, listing.plugins[0].shelf);
    let outcome = Outcome {
        id: 8,
        op: "add".into(),
        plugin: "a.b".into(),
        error: Some(Invalid::new("exists", "a.b")),
        version: String::new(),
    };
    let Ok(Reply::Outcome(o)) = wire::parse(&wire::outcome_line(&outcome)) else {
        panic!()
    };
    assert_eq!(o, outcome);
    assert!(wire::parse(r#"{"t":"pluginop","id":1,"op":"add","plugin":"","ok":false,"code":"rm -rf","detail":"","version":""}"#).is_err(), "an unknown code is malformed");
    assert!(wire::parse(r#"{"t":"plugins","id":-1,"plugins":[]}"#).is_err());
    assert!(
        wire::parse(r#"{"t":"plugins","id":1,"plugins":[{"id":"a.b"}]}"#).is_err(),
        "a truncated plugin is malformed"
    );
    assert!(wire::parse(r#"{"t":"rows"}"#).is_err());
    assert_eq!(
        wire::request_line(
            3,
            "set",
            "a.b",
            vec![
                ("key", Json::Str("n".into())),
                ("value", Json::Num("4".into()))
            ]
        ),
        r#"{"c":"plugins","op":"set","id":3,"plugin":"a.b","key":"n","value":4}"#
    );
}

#[test]
fn st2_the_installed_list_is_the_board_rows_with_a_failure_in_its_own_word() {
    let i18n = english();
    let mut plugins = builtins(&jsondoc::parse("{}").unwrap());
    plugins.push(checksums(
        true,
        Some(Invalid::new("start", "bin/flea-checksums")),
    ));
    let rows = pages::list_rows(&plugins, &i18n);
    assert_eq!(
        rows[0],
        Row::Group {
            id: "plugins.installed".into(),
            label: "Installed".into(),
            switch: None,
            action: Some("Add Plugin".into())
        }
    );
    let drawn: Vec<(String, bool, Option<String>)> = rows[1..]
        .iter()
        .map(|r| match r {
            Row::Plugin {
                name, on, failure, ..
            } => (name.clone(), *on, failure.clone()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        drawn,
        [
            ("Shelf".into(), false, None),
            ("LocalSend".into(), true, None),
            ("Tailscale".into(), true, None),
            ("Dropbox".into(), true, None),
            ("AirDrop".into(), false, None),
            ("Flux".into(), true, None),
            ("Checksums".into(), true, Some("failed to start".into()))
        ]
    );
    assert!(rows[1..].iter().all(Row::focusable));
}

#[test]
fn st2_a_git_plugin_page_is_the_board_sequence() {
    let i18n = english();
    let rows = pages::page_rows(
        &checksums(true, None),
        &Update::Current("0.2.0".into()),
        &i18n,
    );
    assert_eq!(
        rows[0],
        Row::Description {
            text: "Compute and verify a file's checksum from the file menu.".into()
        }
    );
    assert_eq!(
        rows[1],
        Row::Group {
            id: "mtorvik.checksums:enabled".into(),
            label: "Checksums".into(),
            switch: Some(true),
            action: None
        }
    );
    assert!(
        matches!(&rows[2], Row::Choice { labels, selected, available: true, .. } if labels == &["SHA-256", "SHA-1", "MD5"] && selected == "sha256")
    );
    assert!(
        matches!(&rows[3], Row::Check { label, on: true, .. } if label == "Copy the sum to the clipboard")
    );
    assert_eq!(
        rows[5..7],
        [
            Row::Fact {
                text: "Reads the files you choose".into(),
                value: String::new()
            },
            Row::Fact {
                text: "Runs sha256sum, sha1sum or md5sum".into(),
                value: String::new()
            }
        ]
    );
    assert_eq!(
        rows[8],
        Row::Fact {
            text: "Installed from".into(),
            value: "github.com/mtorvik/flea-checksums".into()
        }
    );
    assert!(
        matches!(&rows[9], Row::Action { id, value, chevron: true, .. } if id == pages::UPDATE_ID && value == "Up to date \u{b7} 0.2.0")
    );
    assert!(
        matches!(&rows[10], Row::Action { label, chevron: false, .. } if label == "Remove plugin")
    );
    assert_eq!(rows.len(), 11);
    let off = pages::page_rows(&checksums(false, None), &Update::Checking, &english());
    assert!(
        matches!(
            &off[2],
            Row::Choice {
                available: false,
                ..
            }
        ),
        "a switched-off plugin greys its settings"
    );
    assert!(
        matches!(&off[9], Row::Action { value, chevron: false, .. } if value == "Checking"),
        "Enter does nothing while it checks"
    );
}

#[test]
fn st2_a_built_in_page_has_no_source_group() {
    let i18n = english();
    let localsend = &builtins(&jsondoc::parse("{}").unwrap())[1];
    let rows = pages::page_rows(localsend, &Update::Idle, &i18n);
    assert!(!rows
        .iter()
        .any(|r| r.id() == pages::UPDATE_ID || r.id() == pages::REMOVE_ID));
    assert!(rows.contains(&Row::Fact {
        text: "Runs localsend".into(),
        value: String::new()
    }));
    assert!(rows.contains(&Row::Fact {
        text: "Uses the network".into(),
        value: String::new()
    }));
}

#[test]
fn st2_origins_show_without_scheme_or_suffix() {
    assert_eq!(
        pages::shown_origin("https://github.com/mtorvik/flea-checksums.git"),
        "github.com/mtorvik/flea-checksums"
    );
    assert_eq!(
        pages::shown_origin("git@github.com:me/p.git"),
        "github.com/me/p"
    );
    assert_eq!(pages::shown_origin("/home/gm/p/"), "/home/gm/p");
}

#[test]
fn st2_add_waits_for_text_and_refuses_while_busy() {
    let mut card = pages::AddCard::default();
    assert!(!card.can_add());
    card.text = "   ".into();
    assert!(!card.can_add());
    card.text = "https://github.com/mtorvik/flea-checksums".into();
    assert!(card.can_add());
    card.busy = true;
    assert!(!card.can_add());
}

#[test]
fn st2_every_refusal_code_has_its_sentence() {
    let i18n = english();
    for code in wire::FAILURE_CODES
        .iter()
        .chain(super::super::ERROR_CODES.iter())
    {
        let key = super::super::sentence_key(code);
        assert_ne!(i18n.tr(&key), key, "{key} has English");
    }
}

#[test]
fn st2_a_disabled_or_failed_plugin_contributes_nothing() {
    let state = jsondoc::parse("{}").unwrap();
    let mut plugins = builtins(&state);
    plugins.push(checksums(
        true,
        Some(Invalid::new("start", "bin/flea-checksums")),
    ));
    plugins.push(checksums(false, None));
    let ids: Vec<&str> = pages::contributing(&plugins)
        .map(|p| p.manifest.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "flea.localsend",
            "flea.tailscale",
            "flea.dropbox",
            "flea.flux"
        ],
        "the Shelf ships off, a failed start and a switched-off plugin draw no rows anywhere"
    );
}

#[test]
fn plugin_when_under_rejects_bad_manifest_entries() {
    for under in [
        r#"null"#,
        r#""/srv/shared""#,
        r#"[]"#,
        r#"[42]"#,
        r#"[""]"#,
        r#"["relative/path"]"#,
        r#"["sftp://host/folder"]"#,
        r#"[{"setting":""}]"#,
        r#"[{"setting":"missing"}]"#,
        r#"[{"setting":"copy"}]"#,
        r#"[{"setting":"sum","extra":true}]"#,
    ] {
        let text = CHECKSUMS.replacen(
            r#""minItems":1"#,
            &format!(r#""minItems":1,"under":{under}"#),
            1,
        );
        let invalid = manifest::parse(&text, false).expect_err(under);
        assert_eq!(
            (invalid.code, invalid.detail.as_str()),
            ("block", "when.under"),
            "{under}"
        );
    }
}

#[test]
fn plugin_when_under_checks_all_paths_against_the_resolved_roots() {
    use crate::ui_logic_custom_actions::plugins::{self, Item};

    let raw = CHECKSUMS
        .replace(
            r#""label":"Verify Checksum"#,
            r#""menus":["file","background"],"label":"Verify Checksum"#,
        )
        .replace(
            r#""minItems":1"#,
            r#""minItems":0,"under":["/srv/hold/../shared/./",{"setting":"root"}]"#,
        )
        .replace(
            r#""schema":["#,
            r#""schema":[{"key":"root","type":"string","label":"Sync folder"},"#,
        );
    let manifest = manifest::parse(&raw, false).unwrap();
    let items = |paths: &[&str]| {
        paths
            .iter()
            .map(|&path| Item {
                path: path.into(),
                mime: "text/plain".into(),
                folder: false,
            })
            .collect::<Vec<_>>()
    };
    let settings = |path: &str| vec![("root".into(), Value::Text(path.into()))];
    let configured =
        super::super::contributions::menu_actions_with_settings(&manifest, &settings("/drop"))
            .unwrap();
    let file =
        |paths: &[&str]| !plugins::eligible(&configured, false, &items(paths), "").is_empty();
    let background = |folder| !plugins::eligible(&configured, true, &[], folder).is_empty();

    assert!(file(&["/srv/shared", "/drop/a/b", "/drop/sub/../a"]));
    for outside in [
        "/drop-old/a",
        "/drop2/a",
        "/drop/../outside",
        "sftp://host/drop/a",
    ] {
        assert!(!file(&["/srv/shared/a", outside]), "{outside}");
    }
    assert!(!file(&[]));
    assert!(background("/drop/"));
    assert!(!background("/drop-old"));
    assert!(!background("sftp://host/drop"));

    let unset =
        super::super::contributions::menu_actions_with_settings(&manifest, &settings("")).unwrap();
    assert!(plugins::eligible(&unset, true, &[], "/drop").is_empty());
    assert_eq!(plugins::eligible(&unset, true, &[], "/srv/shared").len(), 1);

    let choice_raw = CHECKSUMS
        .replace(
            r#""label":"Verify Checksum"#,
            r#""menus":["background"],"label":"Verify Checksum"#,
        )
        .replace(
            r#""minItems":1"#,
            r#""minItems":0,"under":[{"setting":"sum"}]"#,
        )
        .replace(r#""sha256""#, r#""/srv/a""#)
        .replace(r#""sha1""#, r#""/srv/b""#);
    let choice_manifest = manifest::parse(&choice_raw, false).unwrap();
    let default_settings = schema::settings(&choice_manifest.schema, None);
    let default_actions = super::super::contributions::menu_actions_with_settings(
        &choice_manifest,
        &default_settings,
    )
    .unwrap();
    assert_eq!(
        plugins::eligible(&default_actions, true, &[], "/srv/a/sub").len(),
        1
    );
    assert!(plugins::eligible(&default_actions, true, &[], "/srv/b/sub").is_empty());
    let choice_actions = super::super::contributions::menu_actions_with_settings(
        &choice_manifest,
        &[("sum".into(), Value::Choice("/srv/b".into()))],
    )
    .unwrap();
    assert_eq!(
        plugins::eligible(&choice_actions, true, &[], "/srv/b/sub").len(),
        1
    );
    assert!(plugins::eligible(&choice_actions, true, &[], "/srv/a/sub").is_empty());
}
