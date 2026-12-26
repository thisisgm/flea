use super::regression_tests::{answer_err, answer_ok, id_op, rig, set_viewport};
use super::*;
use crate::backend::{Backend, Event};
use flea::{
    jsondoc::parse,
    ui_logic_plugin_settings::{emblems::Emblem, manifest, wire},
};
use gpui::{AppContext, TestAppContext};
use std::time::Duration;

#[gpui::test]
fn inactive_service_resolves_xattr_with_zero_plugin_overhead(cx: &mut TestAppContext) {
    cx.update(|cx| {
        assert!(!is_active(cx));
        let mut frame = Frame::new(Some("/home/me"), cx);
        let xattr = [Some(Emblem::Synced), Some(Emblem::Shared)];
        assert_eq!(frame.row("doc.txt", xattr, cx), xattr);
        apply_settings(
            &parse(r#"{"emblemMaxCount":1,"emblemCorner":"top-left"}"#).unwrap(),
            cx,
        );
        assert_eq!(settings(cx), (EmblemCorner::TopLeft, 1));
        let mut frame = Frame::new(Some("/home/me"), cx);
        assert_eq!(
            frame.row("doc.txt", xattr, cx),
            [Some(Emblem::Synced), None]
        );
    });
}

#[gpui::test]
fn plugin_wins_over_xattr_and_omitted_paths_fall_back(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let mut p1 = HashMap::new();
        p1.insert("/home/me/a.txt".into(), [Some(Emblem::Conflict), None]);
        p1.insert("/home/me/cleared.txt".into(), [None, None]);
        let mut p2 = HashMap::new();
        p2.insert("/home/me/a.txt".into(), [Some(Emblem::Synced), None]);
        p2.insert(
            "/home/me/b.txt".into(),
            [Some(Emblem::Syncing), Some(Emblem::Shared)],
        );
        install_for_test(vec![("p1".into(), p1), ("p2".into(), p2)], cx);

        let xattr = [Some(Emblem::Locked), Some(Emblem::Error)];
        let mut frame = Frame::new(Some("/home/me"), cx);
        assert_eq!(
            frame.row("a.txt", xattr, cx),
            [Some(Emblem::Conflict), None]
        );
        assert_eq!(frame.row("cleared.txt", xattr, cx), [None, None]);
        assert_eq!(
            frame.row("b.txt", xattr, cx),
            [Some(Emblem::Syncing), Some(Emblem::Shared)]
        );
        assert_eq!(frame.row("c.txt", xattr, cx), xattr);
    });
}

#[gpui::test]
fn host_dispatches_viewport_batch_sanitizes_response_and_handles_invalidation(
    cx: &mut TestAppContext,
) {
    let (backend, mut lines) = Backend::test_lines();
    let output = backend.test_output();
    let host = cx.new(Host::new);
    host.update(cx, |host, cx| host.test_attach(backend, cx));
    assert_eq!(lines(), Some(wire::request_line(0, "list", "", Vec::new())));

    let parsed = manifest::parse(
        r#"{"schemaVersion":1,"id":"example.emblems","name":"Emblems","version":"1.0.0","author":"Flea","description":"Sync badges","kinds":["emblems"],"entryPoints":{"run":"plugin.py"},"emblems":{}}"#,
        false,
    )
    .unwrap();
    let listing = wire::listing_line(&wire::Listing {
        id: 1,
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
    output.try_send(Event::Plugins(listing)).unwrap();
    cx.run_until_parked();
    cx.update(|cx| sync_host(&host, cx));

    let ready_line = lines().expect("expected ready probe for emblems plugin");
    let ready_id = parse(&ready_line)
        .unwrap()
        .get("id")
        .and_then(Json::as_f64)
        .unwrap() as u64;
    output
        .try_send(Event::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{ready_id},"plugin":"example.emblems","ok":true,"message":{{"op":"ready"}}}}"#
        )))
        .unwrap();
    cx.run_until_parked();

    let win = cx.add_window(|_, _| gpui::Empty);
    let handle = gpui::AnyWindowHandle::from(win);
    cx.update(|cx| {
        sync_host(&host, cx);
        assert!(is_active(cx));
        let service = cx.default_global::<EmblemService>();
        let view = service.windows.entry(handle).or_default();
        view.last_viewport = vec!["/home/me/a.txt".into(), "/home/me/b.txt".into()];
        dispatch_viewport(true, cx);
    });
    cx.run_until_parked();

    let batch_line = lines().expect("expected viewport emblems batch request");
    let batch_doc = parse(&batch_line).unwrap();
    assert_eq!(
        batch_doc
            .get("request")
            .and_then(|r| r.get("op"))
            .and_then(Json::as_str),
        Some("emblems")
    );
    let emblems_id = batch_doc.get("id").and_then(Json::as_f64).unwrap() as u64;

    output
        .try_send(Event::Plugins(format!(
            r#"{{"t":"pluginruntime","id":{emblems_id},"plugin":"example.emblems","ok":true,"message":{{"op":"emblems","emblems":{{"/home/me/a.txt":["bogus","synced","shared","error"],"/outside/evil":["locked"]}}}}}}"#
        )))
        .unwrap();
    cx.run_until_parked();

    cx.update(|cx| {
        let mut frame = Frame::new(Some("/home/me"), cx);
        assert_eq!(
            frame.row("a.txt", [Some(Emblem::Locked), None], cx),
            [Some(Emblem::Synced), Some(Emblem::Shared)]
        );
        assert_eq!(
            frame.row("b.txt", [Some(Emblem::Partial), None], cx),
            [Some(Emblem::Partial), None]
        );
        let mut outside = Frame::new(Some("/outside"), cx);
        assert_eq!(outside.row("evil", [None, None], cx), [None, None]);
    });

    output
        .try_send(Event::Plugins(
            r#"{"t":"pluginevent","plugin":"example.emblems","message":{"op":"invalidate","paths":["/home/me/a.txt"]}}"#
                .into(),
        ))
        .unwrap();
    cx.run_until_parked();

    let refetch_line = lines().expect("invalidation should re-request viewport emblems");
    assert_eq!(
        parse(&refetch_line)
            .unwrap()
            .get("request")
            .and_then(|r| r.get("op"))
            .and_then(Json::as_str),
        Some("emblems")
    );
}

#[gpui::test]
fn error_response_honors_pending_viewport_and_invalidation_reruns(cx: &mut TestAppContext) {
    let (_host, out, mut lines) = rig(cx);
    let handle = gpui::AnyWindowHandle::from(cx.add_window(|_, _| gpui::Empty));
    cx.update(|cx| set_viewport(handle, &["/outside/a"], cx));
    let (id1, _) = id_op(&lines().expect("initial request"));
    // Folder change while id1 is in flight must survive an error reply.
    cx.update(|cx| set_viewport(handle, &["/synced/b"], cx));
    answer_err(&out, id1, "operation", "not a sync folder", cx);
    let rerun_line = lines().expect("viewport rerun must dispatch after error");
    assert!(rerun_line.contains("/synced/b"));
    let (id2, _) = id_op(&rerun_line);
    answer_ok(
        &out,
        id2,
        r#"{"op":"emblems","emblems":{"/synced/b":["synced"]}}"#,
        cx,
    );

    // Invalidation while a request is in flight must also survive an error reply, respecting the 100ms throttle.
    let inv = r#"{"t":"pluginevent","plugin":"example.emblems","message":{"op":"invalidate"}}"#;
    out.try_send(Event::Plugins(inv.into())).unwrap();
    cx.run_until_parked();
    let (id3, _) = id_op(&lines().expect("invalidation request"));
    out.try_send(Event::Plugins(inv.into())).unwrap();
    cx.run_until_parked();
    answer_err(&out, id3, "operation", "daemon restarting", cx);
    assert!(
        lines().is_none(),
        "invalidation rerun must obey 100ms floor"
    );
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    let (id4, _) = id_op(&lines().expect("throttled invalidation rerun after error"));
    answer_ok(
        &out,
        id4,
        r#"{"op":"emblems","emblems":{"/synced/b":["shared"]}}"#,
        cx,
    );
    cx.update(|cx| {
        let mut frame = Frame::new(Some("/synced"), cx);
        assert_eq!(
            frame.row("b", [None, None], cx),
            [Some(Emblem::Shared), None]
        );
    });

    // An error with no pending rerun still never retries.
    cx.update(|cx| set_viewport(handle, &["/outside/c"], cx));
    let (id5, _) = id_op(&lines().expect("third folder request"));
    answer_err(&out, id5, "operation", "not a sync folder", cx);
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert!(lines().is_none(), "error with Rerun::No must not retry");
}
