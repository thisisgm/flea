use super::*;
use flea::ui_logic_plugin_settings::builtin;
use gpui::TestAppContext;
use std::{cell::RefCell, rc::Rc};

const PLUGIN: &str = "example.checksums";

struct Fixture {
    host: Entity<Host>,
    output: async_channel::Sender<Event>,
    lines: Box<dyn FnMut() -> Option<String>>,
}

fn fixture(cx: &mut TestAppContext) -> Fixture {
    let (backend, mut lines) = Backend::test_lines();
    let output = backend.test_output();
    let host = cx.new(Host::new);
    host.update(cx, |host, cx| host.test_attach(backend, cx));
    assert_eq!(lines(), Some(wire::request_line(0, "list", "", Vec::new())));
    Fixture {
        host,
        output,
        lines: Box::new(lines),
    }
}

fn request(f: &mut Fixture, cx: &mut TestAppContext) -> (u64, async_channel::Receiver<Response>) {
    let receiver = f.host.update(cx, |host, cx| {
        host.ready.insert(PLUGIN.into());
        host.answers
            .insert((PLUGIN.into(), "targets".into()), Json::Null);
        host.request_wait(
            PLUGIN,
            Json::Obj(vec![("op".into(), Json::Str("run".into()))]),
            cx,
        )
        .unwrap()
    });
    let id = f.host.read_with(cx, |host, _| host.next);
    assert!((f.lines)().is_some(), "the request reached the owner pipe");
    (id, receiver)
}

fn reply(f: &Fixture, line: String, cx: &mut TestAppContext) {
    f.output.try_send(Event::Plugins(line)).unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn plugin_host_progress_preserves_waiter_until_terminal_reply(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    let responses = Rc::new(RefCell::new(Vec::new()));
    let seen = responses.clone();
    let _subscription = cx.update(|cx| {
        cx.subscribe(&f.host, move |_, response: &Response, _| {
            seen.borrow_mut().push(response.clone());
        })
    });
    let (id, receiver) = request(&mut f, cx);
    reply(
        &f,
        format!(
            r#"{{"t":"pluginprogress","id":{id},"message":{{"op":"progress","message":"Working"}}}}"#
        ),
        cx,
    );
    assert!(matches!(
        receiver.try_recv(),
        Err(async_channel::TryRecvError::Empty)
    ));
    f.host.read_with(cx, |host, _| {
        assert!(host.pending.contains_key(&id));
        assert!(host.waiters.contains_key(&id));
    });
    assert_eq!(responses.borrow().len(), 1);
    assert_eq!(
        responses.borrow()[0]
            .message
            .get("op")
            .and_then(Json::as_str),
        Some("progress")
    );
    reply(
        &f,
        format!(
            r#"{{"t":"pluginruntime","id":{id},"ok":false,"code":"operation","error":"Cannot run","message":{{"op":"error","message":"Cannot run"}}}}"#
        ),
        cx,
    );
    let terminal = receiver.try_recv().unwrap();
    assert!(!terminal.ok);
    assert_eq!(terminal.error, "Cannot run");
    assert_eq!(responses.borrow().len(), 2);
    assert!(!responses.borrow()[1].ok);
    assert!(matches!(
        receiver.try_recv(),
        Err(async_channel::TryRecvError::Closed)
    ));
    f.host.read_with(cx, |host, _| {
        assert!(!host.pending.contains_key(&id));
        assert!(!host.waiters.contains_key(&id));
    });
}

#[gpui::test]
fn plugin_host_busy_request_and_operation_errors_keep_ready_answers(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    for code in ["busy", "request", "operation"] {
        let (id, receiver) = request(&mut f, cx);
        reply(
            &f,
            format!(
                r#"{{"t":"pluginruntime","id":{id},"ok":false,"code":"{code}","error":"Refused"}}"#
            ),
            cx,
        );
        assert!(!receiver.try_recv().unwrap().ok);
        f.host.read_with(cx, |host, _| {
            assert!(host.ready.contains(PLUGIN), "{code}");
            assert!(
                host.answers
                    .contains_key(&(PLUGIN.into(), "targets".into())),
                "{code}"
            );
        });
        assert!(
            (f.lines)().is_none(),
            "{code} must not trigger preparation refresh"
        );
    }
    let (id, receiver) = request(&mut f, cx);
    reply(
        &f,
        format!(r#"{{"t":"pluginruntime","id":{id},"ok":false,"code":"crash","error":"Stopped"}}"#),
        cx,
    );
    assert!(!receiver.try_recv().unwrap().ok);
    f.host.read_with(cx, |host, _| {
        assert!(!host.ready.contains(PLUGIN));
        assert!(host.answers.is_empty());
    });
    assert_eq!(
        (f.lines)(),
        Some(wire::request_line(0, "list", "", Vec::new()))
    );
}

#[gpui::test]
fn plugin_host_pluginop_refreshes_and_listing_retires_cached_answers(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    reply(&f, r#"{"t":"pluginop","id":4,"op":"enable","plugin":"example.checksums","ok":true,"code":"","detail":"","version":"1.0.0"}"#.into(), cx);
    assert_eq!(
        (f.lines)(),
        Some(wire::request_line(0, "list", "", Vec::new()))
    );
    let (_id, _receiver) = request(&mut f, cx);
    reply(&f, r#"{"t":"plugins","id":0,"plugins":[]}"#.into(), cx);
    f.host.read_with(cx, |host, _| {
        assert!(host.ready.is_empty());
        assert!(host.answers.is_empty());
    });
}

#[gpui::test]
fn plugin_host_failure_closes_waiters_and_emits_closed(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    let closed = Rc::new(RefCell::new(0));
    let seen = closed.clone();
    let _subscription = cx.update(|cx| {
        cx.subscribe(&f.host, move |_, _: &Closed, _| {
            *seen.borrow_mut() += 1;
        })
    });
    let (_id, receiver) = request(&mut f, cx);
    f.output.try_send(Event::Drained).unwrap();
    cx.run_until_parked();
    assert_eq!(*closed.borrow(), 1);
    assert!(matches!(
        receiver.try_recv(),
        Err(async_channel::TryRecvError::Closed)
    ));
    f.host.read_with(cx, |host, _| {
        assert!(host.ready.is_empty());
        assert!(host.answers.is_empty());
        assert!(host.pending.is_empty());
        assert!(host.waiters.is_empty());
        assert!(host.backend.is_none());
    });
}

fn tailnet_op(op: &str, ok: bool) -> String {
    format!(r#"{{"t":"pluginop","id":1,"op":"{op}","plugin":"{TAILSCALE}","ok":{ok}}}"#)
}

/// Asks the section, wakes it, then lets the older idle answer arrive before any window asked again.
#[gpui::test]
fn plugin_host_tailnet_wake_outlives_an_idle_answer_still_on_its_way(cx: &mut TestAppContext) {
    let f = fixture(cx);
    let ask = |cx: &mut TestAppContext| {
        f.host.update(cx, |host, cx| {
            host.plugins = flea::ui_logic_plugin_settings::builtin::plugins(&Json::Null).collect();
            let section = Json::Obj(vec![("op".into(), Json::Str("section".into()))]);
            host.request(TAILSCALE, section, cx).unwrap()
        })
    };
    let answer = |id: u64| {
        format!(
            r#"{{"t":"pluginruntime","id":{id},"plugin":"{TAILSCALE}","ok":true,"message":{{"op":"section","rows":[],"peers":[],"idle":true}}}}"#
        )
    };
    let idle = |cx: &mut TestAppContext| f.host.read_with(cx, |host, _| host.tailnet.idle());
    let old = ask(cx);
    reply(&f, tailnet_op("set", true), cx);
    reply(&f, answer(old), cx);
    assert!(!idle(cx), "the older answer silences nothing");
    let new = ask(cx);
    reply(&f, answer(new), cx);
    assert!(idle(cx), "the newer one does");
}

#[gpui::test]
fn plugin_host_tailnet_sleeps_through_a_switch_off_and_a_refused_change(cx: &mut TestAppContext) {
    let f = fixture(cx);
    let epoch = |cx: &mut TestAppContext| f.host.read_with(cx, |host, _| host.tailnet.epoch());
    let before = epoch(cx);
    reply(&f, tailnet_op("disable", true), cx);
    reply(&f, tailnet_op("set", false), cx);
    assert_eq!(epoch(cx), before);
    reply(&f, tailnet_op("enable", true), cx);
    assert_eq!(epoch(cx), before + 1);
}

#[gpui::test]
fn l8_a_lost_owner_keeps_the_built_in_providers_and_drops_its_own_plugins(cx: &mut TestAppContext) {
    let f = fixture(cx);
    let saved = jsondoc::parse(r#"{"plugins":{"flea.dropbox":{"enabled":false}}}"#).unwrap();
    f.host.update(cx, |host, _| {
        host.plugins = builtin::plugins(&saved).collect();
        let mut user = host.plugins[0].clone();
        user.manifest.id = PLUGIN.into();
        user.source = Source::Folder("/plugins/checksums".into());
        host.plugins.push(user);
    });
    f.output.try_send(Event::Drained).unwrap();
    cx.run_until_parked();
    f.host.read_with(cx, |host, _| {
        assert!(host.backend.is_none());
        let kept: Vec<_> = host
            .plugins
            .iter()
            .map(|p| (&p.manifest.id, p.enabled))
            .collect();
        let before: Vec<_> = builtin::plugins(&saved).collect();
        let before: Vec<_> = before.iter().map(|p| (&p.manifest.id, p.enabled)).collect();
        assert_eq!(kept, before);
    });
}

#[gpui::test]
fn plugin_host_startup_settled_waits_for_in_flight_mark_reads(cx: &mut TestAppContext) {
    let dir = crate::dirwake::tests::scratch("plugin-mark-settled");
    let mark_path = dir.path().join("mark.svg");
    std::fs::write(
        &mark_path,
        b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><circle cx='12' cy='12' r='9'/></svg>",
    )
    .unwrap();
    let f = fixture(cx);
    let mut plugin = builtin::plugins(&Json::Null).next().unwrap();
    plugin.mark_path = mark_path.to_str().unwrap().to_owned();
    let listing = wire::listing_line(&wire::Listing {
        id: 1,
        plugins: vec![plugin],
    });
    f.host.update(cx, |host, cx| {
        host.initial_list_pending = true;
        host.receive(&listing, cx);
        assert!(
            !host.initial_list_pending && host.pending.is_empty() && !host.mark_reads.is_empty(),
            "listing reply must clear initial_list_pending and start async mark_reads"
        );
        assert!(
            !host.startup_settled(),
            "startup_settled must stay false while a mark_reads task is in flight"
        );
    });
    cx.run_until_parked();
    f.host.read_with(cx, |host, _| {
        assert!(
            host.marks.contains_key(mark_path.to_str().unwrap()),
            "completed mark read must populate host.marks"
        );
        assert!(
            host.startup_settled(),
            "startup_settled must flip true once all mark_reads finish"
        );
    });
}
