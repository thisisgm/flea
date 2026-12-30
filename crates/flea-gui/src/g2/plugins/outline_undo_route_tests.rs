//! An undo of a native open reaches the pane's own backend while a plugin place holds the pane.
use super::{place_model::*, rail_place_fixture::*};
use crate::{
    backend::{Backend, Event},
    state::Shell,
    window::{dispatch::test_shell::land, navigate::Step, outline::Input},
};
use flea::{
    jsondoc::Json,
    protocol::{Reply, RowFacts},
};
use gpui::{Entity, TestAppContext, VisualTestContext};

const PLACE: &str = "plugin://example.virtual-place/";

fn folders(open: bool) -> Vec<RowFacts> {
    ["A", "B"]
        .map(|name| RowFacts {
            source: Some("1:2:16384".into()),
            name: name.into(),
            dir: true,
            open: open && name == "A",
            ..RowFacts::default()
        })
        .into()
}

fn set_in_place(shell: &Entity<Shell>, cx: &mut VisualTestContext, on: bool) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let mut data = shell.launch.settings.data.clone();
            if let Json::Obj(fields) = &mut data {
                fields.retain(|(key, _)| key != "outline");
                fields.push(("outline".into(), Json::Bool(on)));
            }
            shell.apply_settings(data, window, cx)
        })
    });
}

fn open_mark(shell: &Entity<Shell>, cx: &mut VisualTestContext, row: usize) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.outline_action(0, true, Input::Mark(row), window, cx)
        })
    });
}

fn undone(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let line = r#"{"t":"outlineundone"}"#.to_owned();
            shell.receive(0, Event::Producer(line), window, cx);
        })
    });
}

/// The outline and list lines the pane's own backend was handed since the last call.
fn native(fixture: &mut Fixture, cx: &mut VisualTestContext) -> Vec<Json> {
    fixture.pump(cx);
    std::mem::take(&mut fixture.pane_calls)
        .into_iter()
        .filter(|line| matches!(text(line, "c"), "outline" | "list"))
        .collect()
}

fn undoes(line: &Json) -> bool {
    line.get("undo").and_then(Json::as_bool) == Some(true)
}

fn listing(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, usize, bool) {
    shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        (pane.path().into(), pane.held.listing, pane.busy())
    })
}

fn plugin_active(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |shell, _| {
        let backend = shell.panes[0].as_ref().unwrap().backend.as_ref();
        backend.is_some_and(Backend::plugin_active)
    })
}

#[gpui::test]
fn outline_undo_reaches_the_native_backend_from_a_plugin_place(cx: &mut TestAppContext) {
    let (mut fixture, shell, mut cx) = Fixture::open("virtual-place", cx);
    navigate(&shell, Step::Open("/native".into()), &mut cx);
    land(&shell, &mut cx, "/native", folders(false), 10);
    open_mark(&shell, &mut cx, 0);
    let sent = native(&mut fixture, &mut cx);
    assert!(sent.iter().any(|line| text(line, "c") == "outline"));
    navigate(&shell, Step::OpenPlace(PLACE.into()), &mut cx);
    fixture.pump(&mut cx);
    frame(&mut cx);
    assert!(plugin_active(&shell, &mut cx));
    let before = listing(&shell, &mut cx);
    assert_eq!((before.0.as_str(), before.2), (PLACE, false));
    native(&mut fixture, &mut cx);

    set_in_place(&shell, &mut cx, false);
    let sent = native(&mut fixture, &mut cx);
    assert_eq!(sent.len(), 1, "the undo alone: {sent:?}");
    assert!(undoes(&sent[0]), "{sent:?}");
    assert!(plugin_active(&shell, &mut cx), "the place keeps the pane");
    undone(&shell, &mut cx);
    assert_eq!(listing(&shell, &mut cx), before);

    navigate(&shell, Step::OpenPlace("/other".into()), &mut cx);
    land(&shell, &mut cx, "/other", folders(false), 11);
    set_in_place(&shell, &mut cx, true);
    open_mark(&shell, &mut cx, 0);
    native(&mut fixture, &mut cx);
    set_in_place(&shell, &mut cx, false);
    let sent = native(&mut fixture, &mut cx);
    assert_eq!(sent.len(), 2, "the undo, then the folder again: {sent:?}");
    assert!(undoes(&sent[0]), "{sent:?}");
    assert_eq!(text(&sent[1], "path"), "/other");
    land(&shell, &mut cx, "/other", folders(true), 12);
    assert_eq!(listing(&shell, &mut cx), ("/other".into(), 11, true));
    undone(&shell, &mut cx);
    land(&shell, &mut cx, "/other", folders(false), 13);
    assert_eq!(listing(&shell, &mut cx), ("/other".into(), 13, false));
    navigate(&shell, Step::Refresh(None), &mut cx);
    land(&shell, &mut cx, "/other", folders(false), 14);
    assert_eq!(listing(&shell, &mut cx), ("/other".into(), 14, false));
}

#[gpui::test]
fn outline_a_return_from_a_plugin_place_waits_for_the_listing_after_the_undo(
    cx: &mut TestAppContext,
) {
    let (mut fixture, shell, mut cx) = Fixture::open("virtual-place", cx);
    navigate(&shell, Step::Open("/native".into()), &mut cx);
    land(&shell, &mut cx, "/native", folders(false), 10);
    open_mark(&shell, &mut cx, 0);
    navigate(&shell, Step::OpenPlace(PLACE.into()), &mut cx);
    fixture.pump(&mut cx);
    frame(&mut cx);
    native(&mut fixture, &mut cx);
    set_in_place(&shell, &mut cx, false);
    assert!(undoes(&native(&mut fixture, &mut cx)[0]));

    // The place answers for itself, whatever the native backend still owes.
    let drawn = listing(&shell, &mut cx).1;
    navigate(&shell, Step::Refresh(None), &mut cx);
    fixture.pump(&mut cx);
    frame(&mut cx);
    let again = listing(&shell, &mut cx);
    assert!(again.0 == PLACE && again.1 > drawn && !again.2, "{again:?}");

    navigate(&shell, Step::OpenPlace("/native".into()), &mut cx);
    let sent = native(&mut fixture, &mut cx);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(text(&sent[0], "path"), "/native");
    let commits = |shell: &Shell| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        pane.swap.counters.commits
    };
    let landed = shell.read_with(&cx, |shell, _| commits(shell));

    // The answer to the open was read before the undo, and the pane waits for the same folder.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let rows = folders(true);
            let drew = r#"{"t":"outlinedrew","listing":11,"drawn":[1],"left":[]}"#;
            let listed = Reply::Listed {
                path: "/native".into(),
                total: rows.len(),
            };
            let rows = Reply::Rows {
                start: 0,
                rows,
                listing: 11,
            };
            let folder = flea::protocol::FolderFacts {
                identity: Some((1, 2)),
                ..Default::default()
            };
            for event in [
                Event::Producer(drew.into()),
                Event::FolderListed {
                    reply: listed,
                    folder,
                },
                Event::Reply(rows),
            ] {
                shell.receive(0, event, window, cx);
            }
        })
    });
    for _ in 0..4 {
        cx.advance_clock(std::time::Duration::from_millis(400));
        frame(&mut cx);
    }
    let held = listing(&shell, &mut cx);
    assert!(held.2 && held.1 != 11, "still waiting: {held:?}");
    assert_eq!(shell.read_with(&cx, |shell, _| commits(shell)), landed);

    undone(&shell, &mut cx);
    land(&shell, &mut cx, "/native", folders(false), 12);
    assert_eq!(listing(&shell, &mut cx), ("/native".into(), 12, false));
    shell.read_with(&cx, |shell, _| {
        assert_eq!(commits(shell), landed + 1, "12 alone lands");
        let held = &shell.panes[0].as_ref().unwrap().pane.held;
        assert!(held.rows.iter().all(|row| !row.open));
    });
}

#[gpui::test]
fn outline_a_plugin_listing_settles_no_native_open_of_the_same_number(cx: &mut TestAppContext) {
    let (mut fixture, shell, mut cx) = Fixture::open("virtual-place", cx);
    navigate(&shell, Step::OpenPlace(PLACE.into()), &mut cx);
    fixture.pump(&mut cx);
    frame(&mut cx);
    let numbered = listing(&shell, &mut cx).1 + 1;
    navigate(&shell, Step::OpenPlace("/native".into()), &mut cx);
    land(&shell, &mut cx, "/native", folders(false), 1);
    open_mark(&shell, &mut cx, 0);
    // The native answer is passed over for the place, whose next listing takes the same number.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let line =
                format!(r#"{{"t":"outlinedrew","listing":{numbered},"drawn":[1],"left":[]}}"#);
            shell.receive(0, Event::Producer(line), window, cx);
        })
    });
    navigate(&shell, Step::OpenPlace(PLACE.into()), &mut cx);
    fixture.pump(&mut cx);
    frame(&mut cx);
    assert_eq!(listing(&shell, &mut cx), (PLACE.into(), numbered, false));
    native(&mut fixture, &mut cx);
    set_in_place(&shell, &mut cx, false);
    let sent = native(&mut fixture, &mut cx);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(undoes(&sent[0]), "the open is still out: {sent:?}");
}

#[gpui::test]
fn outline_off_undoes_nothing_a_plugin_place_was_asked_to_open(cx: &mut TestAppContext) {
    let (mut fixture, shell, mut cx) = Fixture::open("virtual-place", cx);
    navigate(&shell, Step::OpenPlace(PLACE.into()), &mut cx);
    fixture.pump(&mut cx);
    frame(&mut cx);
    let photos = shell.read_with(&cx, |shell, _| {
        let held = &shell.panes[0].as_ref().unwrap().pane.held;
        held.rows.iter().position(|row| row.dir).unwrap()
    });
    open_mark(&shell, &mut cx, photos);
    native(&mut fixture, &mut cx);
    set_in_place(&shell, &mut cx, false);
    let sent = native(&mut fixture, &mut cx);
    assert!(
        sent.is_empty(),
        "the place numbers its own listings: {sent:?}"
    );
}

// The place takes the pane's lines for itself, so the native backend learns of the view with the next folder.
#[gpui::test]
fn outline_a_view_chosen_in_a_plugin_place_follows_the_next_folder(cx: &mut TestAppContext) {
    let (mut fixture, shell, mut cx) = Fixture::open("virtual-place", cx);
    navigate(&shell, Step::Open("/native".into()), &mut cx);
    land(&shell, &mut cx, "/native", folders(false), 10);
    open_mark(&shell, &mut cx, 0);
    land(&shell, &mut cx, "/native", folders(true), 11);
    navigate(&shell, Step::OpenPlace(PLACE.into()), &mut cx);
    fixture.pump(&mut cx);
    frame(&mut cx);
    native(&mut fixture, &mut cx);
    let before = listing(&shell, &mut cx);
    assert_eq!((before.0.as_str(), before.2), (PLACE, false));

    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.set_view(crate::window::startup::View::Grid, window, cx)
        })
    });
    let sent = native(&mut fixture, &mut cx);
    assert!(sent.is_empty(), "{sent:?}");
    frame(&mut cx);
    assert_eq!(listing(&shell, &mut cx), before);

    navigate(&shell, Step::OpenPlace("/native".into()), &mut cx);
    let sent = native(&mut fixture, &mut cx);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(text(&sent[0], "path"), "/native");
    land(&shell, &mut cx, "/native", folders(true), 12);
    let sent = native(&mut fixture, &mut cx);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].get("enabled").and_then(Json::as_bool), Some(false));
    land(&shell, &mut cx, "/native", folders(false), 13);
    assert_eq!(listing(&shell, &mut cx), ("/native".into(), 13, false));
    assert!(native(&mut fixture, &mut cx).is_empty());
}
