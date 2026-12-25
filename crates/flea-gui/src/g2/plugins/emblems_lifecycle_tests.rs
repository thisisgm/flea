use super::batching_tests::request_paths;
use super::regression_tests::{answer_ok, id_op, rig, set_viewport};
use super::*;
use crate::backend::Event;
use flea::{
    jsondoc::parse,
    ui_logic_plugin_settings::{emblems::Emblem, manifest, wire},
};
use gpui::{AppContext, TestAppContext};
use std::cell::Cell;
use std::rc::Rc;

#[gpui::test]
fn stopped_event_clears_provider_badges_and_notifies_owners(cx: &mut TestAppContext) {
    let (host, out, mut lines) = rig(cx);
    let owner = cx.new(|_| gpui::Empty);
    let redraws = Rc::new(Cell::new(0usize));
    let hits = redraws.clone();
    cx.update(|cx| {
        cx.observe(&owner, move |_, _| hits.set(hits.get() + 1))
            .detach();
    });
    let win = cx.add_window(|_, _| gpui::Empty);
    let handle = gpui::AnyWindowHandle::from(win);
    win.update(cx, |_, window, cx| {
        file_icons::register_owner(window, owner.entity_id(), cx);
    })
    .unwrap();

    cx.update(|cx| set_viewport(handle, &["/d/a.txt"], cx));
    let (id, _) = id_op(&lines().expect("initial emblems request"));
    answer_ok(
        &out,
        id,
        r#"{"op":"emblems","emblems":{"/d/a.txt":["synced"]}}"#,
        cx,
    );
    cx.update(|cx| {
        let mut frame = Frame::new(Some("/d"), cx);
        assert_eq!(
            frame.row("a.txt", [None, None], cx),
            [Some(Emblem::Synced), None]
        );
    });

    // Simulate idle plugin exit / malformed invalidation reported via pluginevent.
    redraws.set(0);
    out.try_send(Event::Plugins(
        r#"{"t":"pluginevent","plugin":"example.emblems","message":{"op":"stopped","error":"plugin exited"}}"#
            .into(),
    ))
    .unwrap();
    cx.run_until_parked();

    assert!(
        redraws.get() >= 1,
        "stopped event must schedule owner redraw"
    );
    cx.update(|cx| {
        assert!(!is_active(cx), "stopped provider slot must be removed");
        let mut frame = Frame::new(Some("/d"), cx);
        assert_eq!(
            frame.row("a.txt", [None, None], cx),
            [None, None],
            "stale plugin badge must be cleared"
        );
        // Host also marked the provider failed, so sync_host does not immediately restart it.
        sync_host(&host, cx);
        assert!(!is_active(cx));
    });
    // Only the refresh listing request should have been sent, not a ready/emblems restart.
    let refresh_line = lines().expect("expected host refresh after stopped event");
    assert_eq!(
        parse(&refresh_line)
            .unwrap()
            .get("op")
            .and_then(Json::as_str),
        Some("list")
    );
    assert!(lines().is_none());
}

#[gpui::test]
fn same_version_plugin_update_resets_slot_and_requeries_visible_paths(cx: &mut TestAppContext) {
    let (host, out, mut lines) = rig(cx);
    let handle = gpui::AnyWindowHandle::from(cx.add_window(|_, _| gpui::Empty));
    cx.update(|cx| set_viewport(handle, &["/d/doc.txt"], cx));
    let (id1, _) = id_op(&lines().expect("initial emblems batch"));
    answer_ok(
        &out,
        id1,
        r#"{"op":"emblems","emblems":{"/d/doc.txt":["synced"]}}"#,
        cx,
    );
    cx.update(|cx| {
        let mut frame = Frame::new(Some("/d"), cx);
        assert_eq!(
            frame.row("doc.txt", [None, None], cx),
            [Some(Emblem::Synced), None]
        );
    });

    // Simulate an in-app plugin update that keeps the exact same id, version (1.0.0), and settings.
    out.try_send(Event::Plugins(
        r#"{"t":"pluginop","id":9,"op":"update","plugin":"example.emblems","ok":true,"code":"","detail":"","version":"1.0.0"}"#
            .into(),
    ))
    .unwrap();
    cx.run_until_parked();
    let list_req = lines().expect("pluginop triggers list refresh");
    assert_eq!(
        parse(&list_req).unwrap().get("op").and_then(Json::as_str),
        Some("list")
    );

    let parsed = manifest::parse(
        r#"{"schemaVersion":1,"id":"example.emblems","name":"Emblems","version":"1.0.0","author":"Flea","description":"Sync badges","kinds":["emblems","rail-section"],"entryPoints":{"run":"plugin.py"},"emblems":{},"railSection":{"title":"X","label":"X"}}"#,
        false,
    )
    .unwrap();
    let listing = wire::listing_line(&wire::Listing {
        id: 2,
        plugins: vec![wire::Plugin {
            manifest: parsed,
            source: wire::Source::Unknown,
            enabled: true,
            failure: None,
            identity: "id1".into(),
            mark_path: String::new(),
            settings: Vec::new(),
            shelf: None,
        }],
    });
    out.try_send(Event::Plugins(listing)).unwrap();
    cx.run_until_parked();

    cx.update(|cx| sync_host(&host, cx));
    cx.run_until_parked();

    let fresh_line =
        lines().expect("same-version update must reset slot and send fresh emblems request");
    let (id2, op2) = id_op(&fresh_line);
    assert_eq!(op2, "emblems");
    assert_eq!(request_paths(&fresh_line), vec!["/d/doc.txt".to_owned()]);
    // Old stale cache was cleared on slot reset before the new answer arrives.
    cx.update(|cx| {
        let mut frame = Frame::new(Some("/d"), cx);
        assert_eq!(frame.row("doc.txt", [None, None], cx), [None, None]);
    });
    answer_ok(
        &out,
        id2,
        r#"{"op":"emblems","emblems":{"/d/doc.txt":["shared"]}}"#,
        cx,
    );
    cx.update(|cx| {
        let mut frame = Frame::new(Some("/d"), cx);
        assert_eq!(
            frame.row("doc.txt", [None, None], cx),
            [Some(Emblem::Shared), None]
        );
    });
}
