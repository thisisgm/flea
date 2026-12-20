use super::*;
use crate::backend::{Backend, Event};
use crate::g2::plugins::Host;
use flea::jsondoc;
use flea::ui_logic_plugin_settings::{manifest, wire};
use gpui::{AppContext, TestAppContext};

#[gpui::test]
fn sync_host_fetches_once_per_fingerprint_and_refreshes_on_settings_change(
    cx: &mut TestAppContext,
) {
    let (backend, mut lines) = Backend::test_lines();
    let output = backend.test_output();
    let host = cx.new(Host::new);
    host.update(cx, |host, cx| host.test_attach(backend, cx));
    assert_eq!(lines(), Some(wire::request_line(0, "list", "", Vec::new())));

    let parsed = manifest::parse(
        r#"{"schemaVersion":1,"id":"example.icons","name":"Icons","version":"1.0.0","author":"Flea","description":"File icons.","kinds":["file-icons"],"entryPoints":{"run":"run"},"schema":[{"key":"useDesktopApps","label":"Use desktop apps","type":"boolean","defaultValue":false}],"fileIcons":{}}"#,
        false,
    )
    .unwrap();
    let listing = |enabled: bool, use_desktop: bool| {
        wire::listing_line(&wire::Listing {
            id: 1,
            plugins: vec![wire::Plugin {
                manifest: parsed.clone(),
                source: wire::Source::Unknown,
                enabled,
                failure: None,
                identity: String::new(),
                mark_path: String::new(),
                settings: vec![("useDesktopApps".into(), Value::Bool(use_desktop))],
                shelf: None,
            }],
        })
    };

    output
        .try_send(Event::Plugins(listing(true, false)))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| sync_host(&host, cx));
    let ready_request = lines().expect("expected ready probe for user file-icons plugin");
    assert!(
        ready_request.contains(r#""op":"ready""#),
        "got {ready_request}"
    );
    let ready_id = jsondoc::parse(&ready_request)
        .unwrap()
        .get("id")
        .and_then(Json::as_f64)
        .unwrap() as u64;

    output
        .try_send(Event::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{ready_id},"ok":true,"message":{{"op":"ready"}}}}"#
        )))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| sync_host(&host, cx));
    let fetch_request = lines().expect("expected initial file-icons fetch");
    assert!(
        fetch_request.contains(r#""op":"file-icons""#),
        "got {fetch_request}"
    );
    let fetch_id = jsondoc::parse(&fetch_request)
        .unwrap()
        .get("id")
        .and_then(Json::as_f64)
        .unwrap() as u64;

    // Repeated syncs (for example from a second window) must not re-request unchanged plugin state.
    cx.update(|cx| sync_host(&host, cx));
    assert_eq!(lines(), None);

    output
        .try_send(Event::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{fetch_id},"ok":true,"message":{{"op":"file-icons","icons":{{"image/svg+xml":"inkscape"}}}}}}"#
        )))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        sync_host(&host, cx);
        assert_eq!(lines(), None);
        let map = &cx.global::<FileIconService>().map;
        assert_eq!(map.resolve("image/svg+xml"), Some("inkscape"));
    });

    // Changing plugin settings updates the fingerprint and triggers one fresh request.
    output
        .try_send(Event::Plugins(listing(true, true)))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| sync_host(&host, cx));
    let refresh_request = lines().expect("settings change must trigger fresh file-icons fetch");
    assert!(
        refresh_request.contains(r#""op":"file-icons""#),
        "got {refresh_request}"
    );
    let refresh_id = jsondoc::parse(&refresh_request)
        .unwrap()
        .get("id")
        .and_then(Json::as_f64)
        .unwrap() as u64;
    assert_eq!(lines(), None);

    // Disabling the plugin clears the map and ignores a late reply for the disabled plugin.
    output
        .try_send(Event::Plugins(listing(false, true)))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        sync_host(&host, cx);
        assert!(cx.global::<FileIconService>().map.is_empty());
        assert!(cx.global::<FileIconService>().settled.is_empty());
    });
    output
        .try_send(Event::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{refresh_id},"ok":true,"message":{{"op":"file-icons","icons":{{"image/svg+xml":"stale"}}}}}}"#
        )))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        sync_host(&host, cx);
        assert!(cx.global::<FileIconService>().map.is_empty());
    });
}

#[gpui::test]
fn sync_host_retries_after_busy_reply_once_competing_request_finishes(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let output = backend.test_output();
    let host = cx.new(Host::new);
    host.update(cx, |host, cx| host.test_attach(backend, cx));
    assert_eq!(lines(), Some(wire::request_line(0, "list", "", Vec::new())));

    let parsed = manifest::parse(
        r#"{"schemaVersion":1,"id":"example.combo","name":"Combo","version":"1.0.0","author":"Flea","description":"Combo.","kinds":["rail-section","file-icons"],"entryPoints":{"run":"run"},"railSection":{"title":"Combo"},"fileIcons":{}}"#,
        false,
    )
    .unwrap();
    let listing_line = wire::listing_line(&wire::Listing {
        id: 1,
        plugins: vec![wire::Plugin {
            manifest: parsed,
            source: wire::Source::Builtin,
            enabled: true,
            failure: None,
            identity: String::new(),
            mark_path: String::new(),
            settings: Vec::new(),
            shelf: None,
        }],
    });
    output.try_send(Event::Plugins(listing_line)).unwrap();
    cx.run_until_parked();

    // Send initial file-icons request, then have a competing section request in flight when busy returns.
    cx.update(|cx| sync_host(&host, cx));
    let first_fetch = lines().expect("expected initial file-icons request");
    let first_id = jsondoc::parse(&first_fetch)
        .unwrap()
        .get("id")
        .and_then(Json::as_f64)
        .unwrap() as u64;
    let competing_id = host
        .update(cx, |host, cx| {
            host.request(
                "example.combo",
                Json::Obj(vec![("op".into(), Json::Str("section".into()))]),
                cx,
            )
        })
        .unwrap();
    let _ = lines();

    output
        .try_send(Event::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{first_id},"ok":false,"code":"busy","error":"plugin busy","message":{{"op":"error","message":"plugin busy"}}}}"#
        )))
        .unwrap();
    cx.run_until_parked();
    // While competing request is still in flight, sync_host must not spin.
    cx.update(|cx| sync_host(&host, cx));
    assert_eq!(lines(), None);

    // Once the competing request finishes, sync_host retries file-icons cleanly.
    output
        .try_send(Event::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{competing_id},"ok":true,"message":{{"op":"section","rows":[]}}}}"#
        )))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| sync_host(&host, cx));
    let retry_request = lines().expect("file-icons must retry after busy clears");
    assert!(
        retry_request.contains(r#""op":"file-icons""#),
        "got {retry_request}"
    );
    let retry_id = jsondoc::parse(&retry_request)
        .unwrap()
        .get("id")
        .and_then(Json::as_f64)
        .unwrap() as u64;
    output
        .try_send(Event::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{retry_id},"ok":true,"message":{{"op":"file-icons","icons":{{"image/svg+xml":"inkscape"}}}}}}"#
        )))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        sync_host(&host, cx);
        assert_eq!(lines(), None);
        assert_eq!(
            cx.global::<FileIconService>().map.resolve("image/svg+xml"),
            Some("inkscape")
        );
    });
}

fn request_id(line: &str) -> u64 {
    jsondoc::parse(line)
        .ok()
        .and_then(|doc| doc.get("id").and_then(Json::as_f64))
        .map_or(0, |id| id as u64)
}

#[gpui::test]
fn a_new_icon_set_or_accent_refetches_and_swaps_the_shown_icons(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let output = backend.test_output();
    let host = cx.new(Host::new);
    host.update(cx, |host, cx| host.test_attach(backend, cx));
    lines();
    let example = include_str!("../../../../../examples/plugins/file-icons/manifest.json");
    let parsed = manifest::parse(example, false).expect("the example manifest is valid");
    let listing = |stored: &str| {
        let stored = jsondoc::parse(stored).ok();
        wire::listing_line(&wire::Listing {
            id: 1,
            plugins: vec![wire::Plugin {
                settings: flea::ui_logic_plugin_settings::schema::settings(
                    &parsed.schema,
                    stored.as_ref(),
                ),
                manifest: parsed.clone(),
                source: wire::Source::Unknown,
                enabled: true,
                failure: None,
                identity: String::new(),
                mark_path: String::new(),
                shelf: None,
            }],
        })
    };
    let reply = |id: u64, message: &str| {
        Event::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{id},"ok":true,"message":{message}}}"#
        ))
    };
    output
        .try_send(Event::Plugins(listing(r#"{"preset":"papirus"}"#)))
        .ok();
    cx.run_until_parked();
    cx.update(|cx| sync_host(&host, cx));
    let ready = lines().unwrap_or_default();
    output
        .try_send(reply(request_id(&ready), r#"{"op":"ready"}"#))
        .ok();
    cx.run_until_parked();
    let mut shown = |stored: &str, icon: &str, cx: &mut TestAppContext| {
        output.try_send(Event::Plugins(listing(stored))).ok();
        cx.run_until_parked();
        cx.update(|cx| sync_host(&host, cx));
        let fetch = lines().unwrap_or_default();
        assert!(fetch.contains(r#""op":"file-icons""#), "{stored}: {fetch}");
        let icons = format!(r#"{{"op":"file-icons","icons":{{"text/x-python":"{icon}"}}}}"#);
        output.try_send(reply(request_id(&fetch), &icons)).ok();
        cx.run_until_parked();
        cx.update(|cx| {
            sync_host(&host, cx);
            let map = &cx.global::<FileIconService>().map;
            assert_eq!(map.resolve("text/x-python"), Some(icon), "{stored}");
        });
    };
    shown(r#"{"preset":"papirus"}"#, "/i/Papirus/python.svg", cx);
    shown(r#"{"preset":"tela"}"#, "/i/Tela/python.svg", cx);
    shown(
        r#"{"preset":"tela","color":"purple"}"#,
        "/i/Tela-purple/python.svg",
        cx,
    );
    shown(
        r#"{"preset":"tela","color":"purple","variant":"dark"}"#,
        "/i/Tela-purple-dark/python.svg",
        cx,
    );
    assert_eq!(lines(), None, "one request per settings change");
}
