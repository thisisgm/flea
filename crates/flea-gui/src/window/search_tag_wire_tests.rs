//! NDJSON wire integrity, real-backend tag search roundtrip, and contents-search chip suppression (#340).
use super::super::tests::{edit, open};
use super::resolve_query_line;
use flea::{
    jsondoc::{self, Json},
    ui_logic_file_search::Kind,
    ui_logic_rail_places::tagnames,
};
use gpui::TestAppContext;
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

#[test]
fn resolve_query_line_emits_single_line_json_and_leaves_canonical_unchanged() {
    let catalog = crate::row::fit_tests::catalog("en");
    let doc = jsondoc::parse(r#"{"tagNames":{"red":"Urgent","blue":"Client Work"}}"#).unwrap();
    let custom = tagnames::custom_names(&doc);

    let custom_line =
        r#"{"c":"searchquery","query":"tag:Urgent","gen":1,"count":40,"sizes":0}"#.to_owned();
    let rewritten = resolve_query_line(custom_line, &custom, &catalog);
    assert!(
        !rewritten.contains('\n'),
        "rewritten line must be NDJSON: {rewritten:?}"
    );
    let parsed = jsondoc::parse(&rewritten).expect("valid single-line JSON");
    assert_eq!(parsed.get("query").and_then(Json::as_str), Some("tag:Red"));
    assert_eq!(parsed.get("c").and_then(Json::as_str), Some("searchquery"));

    let quoted_line =
        r#"{"c":"searchquery","query":"tag:\"Client Work\" notes","gen":2,"count":40,"sizes":0}"#
            .to_owned();
    let rewritten_quoted = resolve_query_line(quoted_line, &custom, &catalog);
    assert!(!rewritten_quoted.contains('\n'));
    let parsed_quoted = jsondoc::parse(&rewritten_quoted).expect("valid single-line JSON");
    assert_eq!(
        parsed_quoted.get("query").and_then(Json::as_str),
        Some("tag:Blue notes")
    );

    let lower_canonical =
        r#"{"c":"searchquery","query":"tag:red","gen":3,"count":40,"sizes":0}"#.to_owned();
    assert_eq!(
        resolve_query_line(lower_canonical.clone(), &custom, &catalog),
        lower_canonical
    );
}

#[gpui::test]
fn custom_and_canonical_tag_queries_answer_on_real_backend_wire(cx: &mut TestAppContext) {
    let binary = crate::cargo_artifacts::binary("flea");
    assert!(
        binary.is_file(),
        "build the matching flea binary before this test: {}",
        binary.display()
    );
    let made = Command::new("mktemp")
        .args(["-d", "-t", "flea-tag-wire-XXXXXX"])
        .output()
        .expect("mktemp");
    assert!(made.status.success());
    let root = PathBuf::from(String::from_utf8(made.stdout).unwrap().trim());
    let tree = root.join("tree");
    std::fs::create_dir(&tree).unwrap();
    std::fs::write(tree.join("red.txt"), "urgent").unwrap();
    std::fs::write(tree.join("plain.txt"), "plain").unwrap();
    let tree_str = tree.to_str().unwrap().to_owned();

    let mut child = Command::new(&binary)
        .arg("--backend")
        .env("HOME", &root)
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env("XDG_DATA_HOME", root.join("data"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn flea --backend");
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (send, replies) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });

    // List tree and tag red.txt as Red through the real backend.
    writeln!(stdin, r#"{{"c":"list","path":"{}","first":20}}"#, tree_str).unwrap();
    stdin.flush().unwrap();
    let mut red_row = None;
    loop {
        let line = replies
            .recv_timeout(Duration::from_secs(10))
            .expect("list reply");
        let msg = jsondoc::parse(&line).unwrap();
        if msg.get("t").and_then(Json::as_str) == Some("rows")
            && let Some(rows) = msg.get("rows").and_then(Json::as_array)
        {
            for (idx, row) in rows.iter().enumerate() {
                if row.get("n").and_then(Json::as_str) == Some("red.txt") {
                    red_row = Some(idx);
                }
            }
            break;
        }
    }
    let red_row = red_row.expect("red.txt listed");
    writeln!(
        stdin,
        r#"{{"c":"settags","rows":[{red_row}],"op":"add","tag":"Red"}}"#
    )
    .unwrap();
    stdin.flush().unwrap();
    loop {
        let line = replies
            .recv_timeout(Duration::from_secs(10))
            .expect("settags reply");
        let msg = jsondoc::parse(&line).unwrap();
        if msg.get("t").and_then(Json::as_str) == Some("settagged") {
            assert_eq!(msg.get("ok").and_then(Json::as_f64), Some(1.0), "{line}");
            break;
        }
    }

    // Drive Shell::search_update with Red renamed to Urgent and capture the exact wire lines.
    let (handle, mut read) = open(cx);
    edit(cx, handle, |shell, window, cx| {
        let patch = tagnames::patch_slot("red", "Urgent");
        shell.launch.settings.data =
            flea::uistate::patched(&shell.launch.settings.data, &patch).unwrap();
        let host = shell.panes[0].as_mut().unwrap();
        host.path = tree_str.clone();
        shell.search_update(
            0,
            None,
            |search, host| search.open_query("tag:Urgent", host),
            window,
            cx,
        );
    });
    let mut sent = Vec::new();
    while let Some(line) = read() {
        sent.push(line);
    }
    let open_line = sent
        .iter()
        .find(|line| line.contains(r#""c":"searchopen""#))
        .expect("searchopen sent")
        .clone();
    let custom_query_line = sent
        .iter()
        .find(|line| line.contains(r#""c":"searchquery""#))
        .expect("custom searchquery sent")
        .clone();
    assert!(
        !custom_query_line.contains('\n'),
        "custom query must be single-line NDJSON"
    );
    assert!(
        custom_query_line.contains(r#""query":"tag:Red""#),
        "{custom_query_line}"
    );

    // Drive a lowercase canonical tag:red query through the same Shell path.
    edit(cx, handle, |shell, window, cx| {
        shell.search_update(
            0,
            None,
            |search, host| search.open_query("tag:red", host),
            window,
            cx,
        );
    });
    let mut sent_canonical = Vec::new();
    while let Some(line) = read() {
        sent_canonical.push(line);
    }
    let canonical_query_line = sent_canonical
        .iter()
        .find(|line| line.contains(r#""c":"searchquery""#))
        .expect("canonical searchquery sent")
        .clone();
    assert!(!canonical_query_line.contains('\n'));
    assert!(
        canonical_query_line.contains(r#""query":"tag:red""#),
        "{canonical_query_line}"
    );

    // Feed the exact captured GUI lines to the real backend process and verify both answer 1 match.
    writeln!(stdin, "{open_line}").unwrap();
    stdin.flush().unwrap();
    for query_line in [&custom_query_line, &canonical_query_line] {
        let wanted_gen = jsondoc::parse(query_line)
            .unwrap()
            .get("gen")
            .and_then(Json::as_f64)
            .unwrap();
        writeln!(stdin, "{query_line}").unwrap();
        stdin.flush().unwrap();
        let matched_n = loop {
            let line = replies
                .recv_timeout(Duration::from_secs(10))
                .expect("real backend must answer single-line searchquery");
            let msg = jsondoc::parse(&line).unwrap();
            if msg.get("t").and_then(Json::as_str) == Some("searched")
                && msg.get("gen").and_then(Json::as_f64) == Some(wanted_gen)
                && msg.get("walking").and_then(Json::as_bool) == Some(false)
            {
                break msg.get("n").and_then(Json::as_f64);
            }
        };
        assert_eq!(matched_n, Some(1.0), "expected 1 match for {query_line}");
    }

    child.kill().ok();
    child.wait().ok();
    let _ = std::fs::remove_dir_all(&root);
}

#[gpui::test]
fn contents_search_does_not_show_tag_chip(cx: &mut TestAppContext) {
    let (backend, _read) = crate::backend::Backend::test_lines();
    let (shell, cx) = cx.add_window_view(|_, cx| crate::state::tests::shell_with(backend, cx));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            host.search.owner.session.wire.contents = true;
            shell.search_update(
                0,
                None,
                |search, host| search.open_query("tag:Red", host),
                window,
                cx,
            );
        });
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let strip = host.search.strip.borrow();
        assert!(
            strip.prepared.as_ref().is_some_and(|p| p.has_chip()),
            "names search must show tag chip for tag:Red"
        );
    });
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            host.search.owner.session.kind = Kind::Contents;
            cx.notify();
        });
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let strip = host.search.strip.borrow();
        assert!(
            !strip.prepared.as_ref().is_some_and(|p| p.has_chip()),
            "contents search must not show tag chip"
        );
    });
}
