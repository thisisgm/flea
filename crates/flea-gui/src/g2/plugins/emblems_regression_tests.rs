use super::*;
use crate::backend::{Backend, Event};
use flea::{
    jsondoc::parse,
    ui_logic_plugin_settings::{
        emblems::{validate_request, Emblem},
        manifest, wire,
    },
};
use gpui::{AppContext, TestAppContext};
use std::time::Duration;

type Out = async_channel::Sender<Event>;

pub(super) fn answer_ok(out: &Out, id: u64, body: &str, cx: &mut TestAppContext) {
    out.try_send(Event::Plugins(format!(
        r#"{{"t":"pluginruntime","id":{id},"plugin":"example.emblems","ok":true,"message":{body}}}"#
    )))
    .unwrap();
    cx.run_until_parked();
}

pub(super) fn answer_err(out: &Out, id: u64, code: &str, error: &str, cx: &mut TestAppContext) {
    out.try_send(Event::Plugins(format!(
        r#"{{"t":"pluginruntime","id":{id},"plugin":"example.emblems","ok":false,"code":"{code}","error":"{error}","message":null}}"#
    )))
    .unwrap();
    cx.run_until_parked();
}

pub(super) fn id_op(line: &str) -> (u64, String) {
    let doc = parse(line).unwrap();
    let id = doc.get("id").and_then(Json::as_f64).unwrap() as u64;
    let op = doc
        .get("request")
        .and_then(|r| r.get("op"))
        .and_then(Json::as_str)
        .unwrap()
        .to_owned();
    (id, op)
}

pub(super) fn rig(
    cx: &mut TestAppContext,
) -> (Entity<Host>, Out, impl FnMut() -> Option<String> + use<>) {
    let (backend, mut lines) = Backend::test_lines();
    let out = backend.test_output();
    let host = cx.new(Host::new);
    host.update(cx, |host, cx| host.test_attach(backend, cx));
    let _ = lines();
    let parsed = manifest::parse(
        r#"{"schemaVersion":1,"id":"example.emblems","name":"Emblems","version":"1.0.0","author":"Flea","description":"Sync badges","kinds":["emblems","rail-section"],"entryPoints":{"run":"plugin.py"},"emblems":{},"railSection":{"title":"X","label":"X"}}"#,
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
    out.try_send(Event::Plugins(listing)).unwrap();
    cx.run_until_parked();
    cx.update(|cx| sync_host(&host, cx));
    let (rid, _) = id_op(&lines().unwrap());
    answer_ok(&out, rid, r#"{"op":"ready"}"#, cx);
    cx.update(|cx| sync_host(&host, cx));
    (host, out, lines)
}

pub(super) fn set_viewport(handle: gpui::AnyWindowHandle, paths: &[&str], cx: &mut App) {
    cx.default_global::<EmblemService>()
        .windows
        .entry(handle)
        .or_default()
        .last_viewport = paths.iter().map(|p| (*p).to_owned()).collect();
    dispatch_viewport(true, cx);
}

#[gpui::test]
fn non_utf8_bytenames_are_filtered_individually_without_losing_utf8_siblings(
    cx: &mut TestAppContext,
) {
    let (_host, out, mut lines) = rig(cx);
    let handle = gpui::AnyWindowHandle::from(cx.add_window(|_, _| gpui::Empty));
    let bad_name = "caf\u{fffd}\u{0}636166e92e747874";
    let bad_path = format!("/d/{bad_name}");
    cx.update(|cx| {
        let mut frame = Frame::new(Some("/d"), cx);
        let _ = frame.row("a.txt", [None, None], cx);
        let _ = frame.row(bad_name, [Some(Emblem::Partial), None], cx);
        assert_eq!(frame.paths, vec!["/d/a.txt".to_owned()]);
    });
    cx.update(|cx| set_viewport(handle, &["/d/a.txt", &bad_path], cx));
    let line = lines().expect("expected emblems batch for valid sibling");
    let doc = parse(&line).unwrap();
    let req = doc.get("request").unwrap();
    assert_eq!(validate_request(req), Ok(()));
    assert!(!line.contains("636166e92e747874"));
    let (id, _) = id_op(&line);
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
        assert_eq!(
            frame.row(bad_name, [Some(Emblem::Partial), None], cx),
            [Some(Emblem::Partial), None]
        );
    });
}

#[gpui::test]
fn omitted_path_is_evicted_and_falls_back_to_xattr(cx: &mut TestAppContext) {
    let (_host, out, mut lines) = rig(cx);
    let handle = gpui::AnyWindowHandle::from(cx.add_window(|_, _| gpui::Empty));
    cx.update(|cx| set_viewport(handle, &["/d/a"], cx));
    let (id, _) = id_op(&lines().unwrap());
    out.try_send(Event::Plugins(
        r#"{"t":"pluginevent","plugin":"example.emblems","message":{"op":"invalidate","paths":["/d/a"]}}"#
            .into(),
    ))
    .unwrap();
    cx.run_until_parked();
    answer_ok(
        &out,
        id,
        r#"{"op":"emblems","emblems":{"/d/a":["error"]}}"#,
        cx,
    );
    let (id2, op2) = id_op(&lines().expect("expected rerun"));
    assert_eq!(op2, "emblems");
    answer_ok(&out, id2, r#"{"op":"emblems","emblems":{}}"#, cx);
    cx.update(|cx| {
        let mut frame = Frame::new(Some("/d"), cx);
        assert_eq!(
            frame.row("a", [Some(Emblem::Synced), None], cx),
            [Some(Emblem::Synced), None]
        );
    });
}

#[gpui::test]
fn busy_code_retries_with_bounded_backoff_and_operation_error_does_not_spin(
    cx: &mut TestAppContext,
) {
    let (_host, out, mut lines) = rig(cx);
    let handle = gpui::AnyWindowHandle::from(cx.add_window(|_, _| gpui::Empty));
    cx.update(|cx| set_viewport(handle, &["/d/a"], cx));
    let (id, _) = id_op(&lines().unwrap());
    answer_ok(
        &out,
        id,
        r#"{"op":"emblems","emblems":{"/d/a":["synced"]}}"#,
        cx,
    );

    cx.update(|cx| set_viewport(handle, &["/d/a", "/d/b"], cx));
    let (id2, _) = id_op(&lines().unwrap());
    // Backend busy carries code="busy" with plugin id in error.
    answer_err(&out, id2, "busy", "example.emblems", cx);
    // Must not spin immediately at 0ms, and must preserve existing cached badge.
    assert!(lines().is_none(), "busy retry must wait for backoff timer");
    cx.update(|cx| {
        let mut frame = Frame::new(Some("/d"), cx);
        assert_eq!(
            frame.row("a", [None, None], cx),
            [Some(Emblem::Synced), None]
        );
    });

    // Advance past 4 bounded backoff retries (60, 120, 240, 480 ms); 5th busy stops retrying.
    for delay_ms in [65u64, 125, 245, 485] {
        cx.executor().advance_clock(Duration::from_millis(delay_ms));
        cx.run_until_parked();
        let (retry_id, op) = id_op(&lines().expect("expected bounded busy retry"));
        assert_eq!(op, "emblems");
        answer_err(&out, retry_id, "busy", "example.emblems", cx);
    }
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(lines().is_none(), "busy retries must be capped");

    // Plugin operation error whose message happens to mention "busy" must not retry.
    cx.update(|cx| set_viewport(handle, &["/d/a"], cx));
    let (id3, _) = id_op(&lines().unwrap());
    answer_err(&out, id3, "operation", "database is busy", cx);
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(lines().is_none(), "operation error must never retry");
}

#[gpui::test]
fn non_emblems_completion_dispatches_dirty_viewport(cx: &mut TestAppContext) {
    let (host, out, mut lines) = rig(cx);
    let handle = gpui::AnyWindowHandle::from(cx.add_window(|_, _| gpui::Empty));
    let sid = host
        .update(cx, |host, cx| {
            host.request("example.emblems", parse(r#"{"op":"section"}"#).unwrap(), cx)
        })
        .unwrap();
    let _ = lines();
    cx.update(|cx| set_viewport(handle, &["/d/a"], cx));
    assert!(lines().is_none(), "should wait while section is pending");
    answer_ok(&out, sid, r#"{"op":"section","rows":[]}"#, cx);
    let (_, op) = id_op(&lines().expect("expected emblems dispatch after section finished"));
    assert_eq!(op, "emblems");
}

#[gpui::test]
fn closed_window_is_removed_and_empty_viewport_flushes(cx: &mut TestAppContext) {
    let (_host, out, mut lines) = rig(cx);
    let w1 = cx.add_window(|_, _| gpui::Empty);
    let h1 = gpui::AnyWindowHandle::from(w1);
    let gone: Vec<String> = (0..250).map(|i| format!("/closed/{i}")).collect();
    let gone_refs: Vec<&str> = gone.iter().map(String::as_str).collect();
    cx.update(|cx| set_viewport(h1, &gone_refs, cx));
    let (id, _) = id_op(&lines().unwrap());
    answer_ok(&out, id, r#"{"op":"emblems","emblems":{}}"#, cx);
    w1.update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();

    let w2 = cx.add_window(|_, _| gpui::Empty);
    let h2 = gpui::AnyWindowHandle::from(w2);
    let live: Vec<String> = (0..40).map(|i| format!("/live/{i}")).collect();
    let live_refs: Vec<&str> = live.iter().map(String::as_str).collect();
    cx.update(|cx| set_viewport(h2, &live_refs, cx));
    let line = lines().unwrap();
    assert_eq!(
        cx.update(|cx| cx.default_global::<EmblemService>().windows.len()),
        1
    );
    assert_eq!(line.matches("/closed/").count(), 0);
    assert_eq!(line.matches("/live/").count(), 40);
    let (id2, _) = id_op(&line);
    answer_ok(&out, id2, r#"{"op":"emblems","emblems":{}}"#, cx);

    // Empty viewport frame flushes last_viewport to empty so later invalidation sends no RPC.
    w2.update(cx, |_, window, cx| {
        begin_frame(window, cx);
        Frame::new(Some("/empty"), cx).finish(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        cx.update(|cx| cx.default_global::<EmblemService>().windows[&h2]
            .last_viewport
            .is_empty())
    );
}

#[gpui::test]
fn off_viewport_invalidation_is_ignored_and_invalidation_loop_is_throttled(
    cx: &mut TestAppContext,
) {
    let (_host, out, mut lines) = rig(cx);
    let handle = gpui::AnyWindowHandle::from(cx.add_window(|_, _| gpui::Empty));
    cx.update(|cx| set_viewport(handle, &["/d/a"], cx));
    let (id, _) = id_op(&lines().unwrap());
    answer_ok(
        &out,
        id,
        r#"{"op":"emblems","emblems":{"/d/a":["synced"]}}"#,
        cx,
    );

    // Off-viewport path-scoped invalidation causes zero RPCs.
    out.try_send(Event::Plugins(
        r#"{"t":"pluginevent","plugin":"example.emblems","message":{"op":"invalidate","paths":["/other/x"]}}"#
            .into(),
    ))
    .unwrap();
    cx.run_until_parked();
    assert!(
        lines().is_none(),
        "off-viewport invalidation must send no RPC"
    );

    // Repeated inline invalidations before every reply cannot loop tightly without clock advance.
    let mut requests = 0usize;
    out.try_send(Event::Plugins(
        r#"{"t":"pluginevent","plugin":"example.emblems","message":{"op":"invalidate"}}"#.into(),
    ))
    .unwrap();
    cx.run_until_parked();
    // Existing badge stays visible while refetching (zero flicker).
    cx.update(|cx| {
        let mut frame = Frame::new(Some("/d"), cx);
        assert_eq!(
            frame.row("a", [None, None], cx),
            [Some(Emblem::Synced), None]
        );
    });
    while let Some(line) = lines() {
        let (req_id, _) = id_op(&line);
        requests += 1;
        assert!(requests <= 4, "invalidation loop was not throttled");
        out.try_send(Event::Plugins(
            r#"{"t":"pluginevent","plugin":"example.emblems","message":{"op":"invalidate"}}"#
                .into(),
        ))
        .unwrap();
        answer_ok(
            &out,
            req_id,
            r#"{"op":"emblems","emblems":{"/d/a":["synced"]}}"#,
            cx,
        );
    }
    assert_eq!(requests, 1);
}

#[gpui::test]
fn network_and_phone_mount_paths_are_skipped_by_emblems_batches(cx: &mut TestAppContext) {
    let (_host, _out, mut lines) = rig(cx);
    let handle = gpui::AnyWindowHandle::from(cx.add_window(|_, _| gpui::Empty));
    cx.update(|cx| {
        record_folder_class("/mnt/nas", "network", cx);
        record_folder_class("/mnt/phone", "phone", cx);
        let mut remote_frame = Frame::new(Some("/mnt/nas"), cx);
        assert_eq!(remote_frame.row("a.txt", [None, None], cx), [None, None]);
        assert!(remote_frame.paths.is_empty());
        set_viewport(
            handle,
            &[
                "/mnt/nas/a.txt",
                "/mnt/phone/DCIM/b.jpg",
                "/run/user/1000/gvfs/smb-share:server=nas,share=data/c.txt",
                "/home/me/local.txt",
            ],
            cx,
        );
    });
    let line = lines().expect("expected batch with local path only");
    assert!(line.contains("/home/me/local.txt"));
    assert!(!line.contains("/mnt/nas"));
    assert!(!line.contains("/mnt/phone"));
    assert!(!line.contains("smb-share"));
}
