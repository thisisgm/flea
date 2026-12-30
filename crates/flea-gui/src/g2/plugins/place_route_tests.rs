//! A place's long operation never holds its pane, a cancel reaches its plugin, and a refusal is said in the plugin's own words.
use super::{
    place_jobs::Jobs, place_model::*, place_route::outcome, rail_place_fixture::*, Response,
};
use crate::{state::Shell, window::navigate::Step};
use flea::jsondoc::Json;
use gpui::{Entity, TestAppContext, VisualTestContext};

const PLUGIN: &str = "example.virtual-place";
const ROOT: &str = "plugin://example.virtual-place/";
const PHOTOS: &str = "plugin://example.virtual-place/Photos";

fn settle(fixture: &mut Fixture, cx: &mut VisualTestContext) {
    for _ in 0..2 {
        fixture.pump(cx);
        frame(cx);
    }
}

fn go(fixture: &mut Fixture, shell: &Entity<Shell>, uri: &str, cx: &mut VisualTestContext) {
    navigate(shell, Step::OpenPlace(uri.into()), cx);
    settle(fixture, cx);
}

/// A copy of the root's first file into Photos, which the plugin has been asked for and not answered.
fn copying(cx: &mut TestAppContext) -> (Fixture, Entity<Shell>, VisualTestContext) {
    let (mut fixture, shell, mut cx) = Fixture::open("virtual-place", cx);
    go(&mut fixture, &shell, ROOT, &mut cx);
    fixture.hold = &["copy", "rename"];
    let verb = |action: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                s.panes[0].as_mut().unwrap().pane.cursor = 0;
                assert!(s.clipboard_action(action, window, cx));
            })
        });
    };
    verb("copy", &mut cx);
    settle(&mut fixture, &mut cx);
    go(&mut fixture, &shell, PHOTOS, &mut cx);
    verb("paste", &mut cx);
    settle(&mut fixture, &mut cx);
    assert_eq!(fixture.held.len(), 1, "{:?}", fixture.pane_calls);
    (fixture, shell, cx)
}

fn running(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |s, cx| {
        let view = s.operation_view(0).unwrap().read(cx);
        view.model.wire.transfer.running
    })
}

fn here(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, _| {
        let held = &s.panes[0].as_ref().unwrap().pane.held;
        held.rows.iter().map(|row| row.name.clone()).collect()
    })
}

fn send(shell: &Entity<Shell>, line: &str, cx: &mut VisualTestContext) {
    shell.update(cx, |s, _| {
        let backend = s.panes[0].as_ref().unwrap().backend.as_ref().unwrap();
        backend.operation(line.into()).unwrap()
    });
}

fn error(sentence: &str) -> Json {
    object(&[("op", string("error")), ("message", string(sentence))])
}

#[gpui::test]
fn l8_a_running_place_transfer_answers_its_pane_and_its_cancel(cx: &mut TestAppContext) {
    let (mut fixture, shell, mut cx) = copying(cx);
    assert!(
        running(&shell, &mut cx),
        "the card is up while the plugin works"
    );
    // The pane still scrolls the listing it shows.
    let before = shell.read_with(&cx, |s, _| {
        s.panes[0].as_ref().unwrap().pane.held.rows.len()
    });
    send(&shell, r#"{"c":"window","start":0,"count":50}"#, &mut cx);
    settle(&mut fixture, &mut cx);
    assert_eq!(here(&shell, &mut cx).len(), before);
    // Another folder of the busy plugin waits its turn instead of failing.
    navigate(&shell, Step::OpenPlace(ROOT.into()), &mut cx);
    settle(&mut fixture, &mut cx);
    let lists = fixture.count("list");
    cx.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.operation_view(0).unwrap().update(cx, |view, _| {
                view.model.cancel_transfer();
            });
            s.flush_operations(0, cx);
        })
    });
    fixture.hold = &["copy", "cancel"];
    settle(&mut fixture, &mut cx);
    assert_eq!(fixture.count("cancel"), 1, "the plugin is told to stop");
    fixture.answer_held("start", Json::Null, "plugin stopped");
    fixture.answer_held("", object(&[("op", string("done"))]), "");
    settle(&mut fixture, &mut cx);
    assert!(!running(&shell, &mut cx));
    let (receipt, refused) = said(&shell, &mut cx);
    assert!(receipt.contains("cancelled"), "{receipt}");
    assert!(refused.is_empty(), "a cancel is no failure: {refused:?}");
    assert!(fixture.count("list") > lists, "the waiting folder is read");
    assert!(here(&shell, &mut cx).contains(&"notes.txt".into()));
}

#[gpui::test]
fn l8_a_place_refusal_is_said_in_the_plugins_own_words(cx: &mut TestAppContext) {
    let (mut fixture, shell, mut cx) = copying(cx);
    fixture.answer_held(
        "operation",
        error("Item is read only."),
        "Item is read only.",
    );
    settle(&mut fixture, &mut cx);
    assert!(!running(&shell, &mut cx));
    let (_, refused) = said(&shell, &mut cx);
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].contains("Item is read only."), "{refused:?}");
    // The inline editor keeps the draft and says the plugin's reason under it.
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.rename_open(0, 0, window, cx);
            let edit = s.rename.edit.as_mut().unwrap();
            edit.entry.text = "sea.png".into();
            edit.entry.marked = None;
            s.rename_commit(cx);
        })
    });
    settle(&mut fixture, &mut cx);
    let sentence = "This album is shared.";
    fixture.answer_held("operation", error(sentence), sentence);
    settle(&mut fixture, &mut cx);
    shell.read_with(&cx, |s, _| {
        assert_eq!(s.rename.edit.as_ref().unwrap().error, sentence);
    });
}

fn response(ok: bool, message: Json, error: &str) -> Response {
    Response {
        id: 1,
        plugin: PLUGIN.into(),
        request: Json::Null,
        message,
        ok,
        code: String::new(),
        error: error.into(),
    }
}

#[test]
fn l8_an_outcome_keeps_the_reason_and_never_shows_an_id_or_a_control() {
    let said = |response| outcome(response, "Virtual Place", || "busy".into()).unwrap_err();
    let done = object(&[("op", string("done"))]);
    assert_eq!(
        outcome(response(true, done.clone(), ""), "", String::new),
        Ok(done)
    );
    assert_eq!(said(response(false, error("Full."), "Full.")), "Full.");
    assert_eq!(said(response(true, error("Full."), "")), "Full.");
    assert_eq!(said(response(false, Json::Null, "No\u{1b}pe\n")), "Nope");
    assert_eq!(said(response(false, Json::Null, PLUGIN)), "busy");
    assert_eq!(said(response(false, Json::Null, "plugin busy")), "busy");
    for empty in ["", "\n", "Virtual Place"] {
        assert_eq!(
            said(response(false, Json::Null, empty)),
            "Plugin is unavailable. Enable it in Settings, Plugins."
        );
    }
    let long = "x".repeat(super::limits::TEXT * 2);
    assert_eq!(
        said(response(false, Json::Null, &long)).len(),
        super::limits::TEXT
    );
}

#[test]
fn l8_jobs_wait_for_their_own_plugin_and_a_cancel_stops_only_what_was_asked() {
    let mut jobs = Jobs::default();
    let _first = jobs.add(1, "a");
    let second = jobs.add(2, "a");
    let _other = jobs.add(3, "b");
    assert!(jobs.ahead("a", Some(1)).is_none());
    assert!(jobs.ahead("b", Some(3)).is_none());
    let before = jobs.ahead("a", Some(2)).unwrap();
    let listing = jobs.ahead("a", None).unwrap();
    assert!(jobs.ask(1));
    assert_eq!(jobs.cancel(2), None, "the plugin never had it");
    assert!(second.is_closed());
    assert!(!jobs.ask(2));
    assert_eq!(jobs.cancel(1).as_deref(), Some("a"));
    assert_eq!(jobs.cancel(1), None, "one stop is enough");
    jobs.cancel_answered(1, false);
    assert_eq!(jobs.cancel(1).as_deref(), Some("a"));
    jobs.cancel_answered(1, true);
    assert_eq!(jobs.cancel(1), None);
    assert!(jobs.end(1));
    assert!(before.is_closed() && !listing.is_closed());
    assert!(jobs.end(2));
    assert!(listing.is_closed());
    assert!(!jobs.end(3), "never cancelled");
}

#[gpui::test]
fn saturated_place_still_sends_cancel(cx: &mut TestAppContext) {
    let (mut fixture, shell, mut cx) = copying(cx);
    fixture.hold = &["copy", "cancel", "list"];
    let host = shell.read_with(&cx, |s, _| s.plugins.host.clone().unwrap());
    host.update(&mut cx, |host, cx| {
        let list = object(&[("op", string("list"))]);
        for _ in host.pending_count()..super::limits::PENDING {
            assert!(host.request(PLUGIN, list.clone(), cx).is_some());
        }
        assert!(host.request(PLUGIN, list, cx).is_none());
    });
    settle(&mut fixture, &mut cx);
    assert_eq!(fixture.held.len(), 16);
    cx.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.operation_view(0).unwrap().update(cx, |view, _| {
                view.model.cancel_transfer();
            });
            s.flush_operations(0, cx);
        })
    });
    settle(&mut fixture, &mut cx);
    assert_eq!(fixture.count("cancel"), 1);
}
