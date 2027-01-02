//! Quick Look asks an enabled previewer plugin for a file it cannot show and draws only its plain answer.
use super::preview_tests::{body, draw, file, opened, press};
use super::test_shell::{land, set_cursor};
use crate::{backend::Backend, backend::Event as BackendEvent, g2::quick_look_overlay::Body};
use flea::{
    jsondoc::{self, Json},
    ui_logic_plugin_settings::{
        manifest,
        wire::{self, Listing, Plugin, Source},
    },
};
use gpui::TestAppContext;

fn previewer() -> Plugin {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugins/torrent-preview/manifest.json");
    Plugin {
        manifest: manifest::parse(&std::fs::read_to_string(path).unwrap(), false).unwrap(),
        source: Source::Folder("/plugins/torrent-preview".into()),
        enabled: true,
        failure: None,
        identity: String::new(),
        mark_path: String::new(),
        settings: Vec::new(),
        shelf: None,
    }
}

#[gpui::test]
fn quick_look_shows_a_previewer_plugin_text_for_an_unsupported_file(cx: &mut TestAppContext) {
    let (shell, mut cx, _pane) = opened(cx);
    let (owner, mut lines) = Backend::test_lines();
    let output = owner.test_output();
    cx.update(|_, cx| {
        crate::g2::plugins::service(cx).update(cx, |host, cx| host.test_attach(owner, cx))
    });
    output
        .try_send(BackendEvent::Plugins(wire::listing_line(&Listing {
            id: 0,
            plugins: vec![previewer()],
        })))
        .unwrap();
    draw(&mut cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("ubuntu.torrent", "application-x-bittorrent")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    assert!(
        matches!(body(&shell, &mut cx), Some(Body::Pending)),
        "the preview remains pending until the plugin answers"
    );
    let asked: Vec<Json> = std::iter::from_fn(&mut lines)
        .filter_map(|line| jsondoc::parse(&line).ok())
        .filter(|d| {
            d.get("request")
                .and_then(|r| r.get("op"))
                .and_then(Json::as_str)
                == Some("preview")
        })
        .collect();
    assert_eq!(asked.len(), 1, "one preview ask for the cursor file");
    assert_eq!(
        asked[0]
            .get("request")
            .and_then(|r| r.get("paths"))
            .and_then(Json::as_array)
            .unwrap(),
        &[Json::Str("/files/ubuntu.torrent".into())]
    );
    let id = asked[0].get("id").and_then(Json::as_f64).unwrap();
    output
        .try_send(BackendEvent::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{id},"plugin":"example.torrent-preview","ok":true,"message":{{"op":"preview","text":"ubuntu.iso\n<i>4.7 GB</i>"}},"progress":[],"code":"","error":""}}"#
        )))
        .unwrap();
    draw(&mut cx);
    let Some(Body::Doc(doc)) = body(&shell, &mut cx) else {
        panic!("the plugin text replaces the refusal")
    };
    let crate::g2::quick_look_overlay::doc::View::Code(code) = &doc.view else {
        panic!("plain text view")
    };
    let shown = code.read_with(&cx, |code, _| code.lines.plain_lines());
    assert_eq!(
        shown,
        vec!["ubuntu.iso".to_string(), "<i>4.7 GB</i>".to_string()],
        "markup stays literal"
    );
}

fn preview_asks(lines: &mut dyn FnMut() -> Option<String>) -> Vec<Json> {
    std::iter::from_fn(lines)
        .filter_map(|line| jsondoc::parse(&line).ok())
        .filter(|d| {
            d.get("request")
                .and_then(|r| r.get("op"))
                .and_then(Json::as_str)
                == Some("preview")
        })
        .collect()
}

#[gpui::test]
fn quick_look_drops_the_plugin_ask_of_a_file_it_stepped_past(cx: &mut TestAppContext) {
    let (shell, mut cx, _pane) = opened(cx);
    let (owner, mut lines) = Backend::test_lines();
    let output = owner.test_output();
    cx.update(|_, cx| {
        crate::g2::plugins::service(cx).update(cx, |host, cx| host.test_attach(owner, cx))
    });
    let mut second = previewer();
    second.manifest.id = "example.torrent-second".into();
    let listing = wire::listing_line(&Listing {
        id: 0,
        plugins: vec![previewer(), second],
    });
    output.try_send(BackendEvent::Plugins(listing)).unwrap();
    draw(&mut cx);
    let torrent = "application-x-bittorrent";
    let rows = vec![file("a.torrent", torrent), file("b.torrent", torrent)];
    land(&shell, &mut cx, "/files", rows, 2);
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    let _ = preview_asks(&mut lines);
    press(&mut cx, "escape");
    press(&mut cx, "space");
    let first = preview_asks(&mut lines);
    assert_eq!(first.len(), 1);
    assert_eq!(
        first[0].get("plugin").and_then(Json::as_str),
        Some("example.torrent-preview")
    );
    assert!(
        shell.read_with(&cx, |s, _| {
            s.quick_look.as_ref().is_some_and(|h| h.previewer_stored())
        }),
        "the ask is stored on the existing card"
    );
    press(&mut cx, "down");
    draw(&mut cx);
    let current = preview_asks(&mut lines);
    assert_eq!(current.len(), 1, "the new frame asks its first plugin");
    assert_eq!(
        current[0].get("request").and_then(|r| r.get("paths")),
        Some(&Json::Arr(vec![Json::Str("/files/b.torrent".into())]))
    );
    // The stepped-past file's first plugin declines; its second plugin is never asked.
    let id = first[0].get("id").and_then(Json::as_f64).unwrap();
    output
        .try_send(BackendEvent::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{id},"plugin":"example.torrent-preview","ok":true,"message":{{"op":"done"}},"progress":[],"code":"","error":""}}"#
        )))
        .unwrap();
    draw(&mut cx);
    let stale = Json::Arr(vec![Json::Str("/files/a.torrent".into())]);
    let asks = preview_asks(&mut lines);
    assert!(
        asks.iter()
            .all(|d| d.get("request").and_then(|r| r.get("paths")) != Some(&stale)),
        "{} stale asks",
        asks.len()
    );
    // Positive control: declining b.torrent's first plugin asks its second plugin.
    let id = current[0].get("id").and_then(Json::as_f64).unwrap();
    output
        .try_send(BackendEvent::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{id},"plugin":"example.torrent-preview","ok":true,"message":{{"op":"done"}},"progress":[],"code":"","error":""}}"#
        )))
        .unwrap();
    draw(&mut cx);
    let next = preview_asks(&mut lines);
    assert_eq!(next.len(), 1, "the decline reaches the waiting frame");
    assert_eq!(
        next[0].get("plugin").and_then(Json::as_str),
        Some("example.torrent-second")
    );
    assert_eq!(
        next[0].get("request").and_then(|r| r.get("paths")),
        Some(&Json::Arr(vec![Json::Str("/files/b.torrent".into())]))
    );
}

#[gpui::test]
fn full_plugin_host_falls_back_to_unsupported_instead_of_staying_pending(cx: &mut TestAppContext) {
    let (shell, mut cx, _pane) = opened(cx);
    let (owner, _lines) = Backend::test_lines();
    let output = owner.test_output();
    let host = cx.update(|_, cx| {
        let host = crate::g2::plugins::service(cx);
        host.update(cx, |host, cx| host.test_attach(owner, cx));
        host
    });
    output
        .try_send(BackendEvent::Plugins(wire::listing_line(&Listing {
            id: 0,
            plugins: vec![previewer()],
        })))
        .unwrap();
    draw(&mut cx);
    host.update(&mut cx, |host, cx| {
        for _ in 0..16 {
            assert!(host
                .request(
                    "example.torrent-preview",
                    Json::Obj(vec![("op".into(), Json::Str("run".into()))]),
                    cx,
                )
                .is_some());
        }
        assert!(host
            .request_wait(
                "example.torrent-preview",
                Json::Obj(vec![("op".into(), Json::Str("preview".into()))]),
                cx,
            )
            .is_none());
    });
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("ubuntu.torrent", "application-x-bittorrent")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    draw(&mut cx);
    assert!(
        matches!(body(&shell, &mut cx), Some(Body::CannotShow { .. })),
        "rejected plugin preview falls back to the unsupported card instead of staying pending"
    );
    let revealed = shell.read_with(&cx, |shell, cx| {
        shell
            .quick_look
            .as_ref()
            .is_some_and(|host| host.view.read(cx).is_revealed())
    });
    assert!(revealed, "fallback refusal card must reveal");
}

#[path = "quick_look_plugin_pages_tests.rs"]
mod pages;
