//! A network reply opens only in the pane state it was asked from, and an explicit answer on its card asks again.
use super::*;
use crate::g2::rail_places::producer::Choice;
use crate::window::navigate::Step;
use gpui::VisualContext;

fn place(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.place().into()
    })
}

fn effect(shell: &Entity<Shell>, effect: Effect, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.network_service(&effect, window, cx))
    });
    frame(cx);
}

fn go(shell: &Entity<Shell>, path: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell
                .step(0, Step::OpenPlace(path.into()), window, cx)
                .unwrap()
        })
    });
    frame(cx);
}

fn opened(origin: u64) -> Effect {
    Effect::Open {
        path: "/fixture/late".into(),
        uri: "smb://late.test/share".into(),
        label: "Late".into(),
        origin,
    }
}

fn origin(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> u64 {
    shell.update(cx, |shell, _| shell.network_origin(0))
}

/// The pane's listing of `path` lands.
fn settle(shell: &Entity<Shell>, path: &str, cx: &mut VisualTestContext) {
    let listing = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.greatest_listing + 1
    });
    crate::window::dispatch::test_shell::land(shell, cx, path, Vec::new(), listing);
    shell.read_with(cx, |shell, _| {
        assert!(!shell.panes[0].as_ref().unwrap().pane.busy())
    });
}

/// An empty history lands for the left pane.
fn recent(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.recent_completed(0, Vec::new(), Choice::default(), window, cx);
            assert!(shell.panes[0].as_ref().unwrap().recent.on);
        })
    });
    frame(cx);
}

#[gpui::test]
fn network_seat_a_newer_place_or_the_trash_outranks_a_late_share(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
    let asked = origin(&shell, &mut cx);
    let start = place(&shell, &mut cx);
    go(&shell, "/fixture/newer", &mut cx);
    effect(&shell, opened(asked), &mut cx);
    assert_eq!(place(&shell, &mut cx), "/fixture/newer");
    // Coming back to the same folder is a navigation too.
    go(&shell, &start, &mut cx);
    effect(&shell, opened(asked), &mut cx);
    assert_eq!(place(&shell, &mut cx), start);

    let asked = origin(&shell, &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            // The real monitor's thread would wake this executor from outside the test.
            shell.mount_trash(window, cx);
            let pane = shell.trash.as_ref().unwrap().pane.clone();
            pane.update(cx, |pane, _| pane.monitor_start = None);
            shell.trash_action("openTrash", window, cx);
        })
    });
    frame(&mut cx);
    effect(&shell, opened(asked), &mut cx);
    assert_eq!(
        place(&shell, &mut cx),
        start,
        "the Trash stays over its folder"
    );
}

#[gpui::test]
fn network_seat_a_late_server_listing_covers_no_newer_place(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
    for moved in [true, false] {
        let asked = origin(&shell, &mut cx);
        if moved {
            go(&shell, "/fixture/newer", &mut cx);
        }
        let shares = Effect::Shares {
            uri: "smb://bare.test/".into(),
            label: "Bare".into(),
            names: vec!["share".into()],
            origin: asked,
        };
        effect(&shell, shares, &mut cx);
        let covered = shell.read_with(&cx, |shell, cx| {
            let network = shell.rail.as_ref().unwrap().network.as_ref().unwrap();
            network.shares.read(cx).model.open
        });
        assert_eq!(covered, !moved, "moved={moved}");
    }
}

#[gpui::test]
fn network_seat_a_submitted_retry_card_asks_from_the_place_shown_now(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    cx.replace_root_view(|_, _| crate::window::root::Root {
        shell: shell.clone(),
    });
    let asked = origin(&shell, &mut cx);
    go(&shell, "/fixture/newer", &mut cx);
    let retry = Effect::Retry {
        uri: "smb://tester@retry.test/share".into(),
        label: "Share".into(),
        origin: asked,
        error: "network.password_needed",
        args: vec![],
        connect_failed: false,
        password: Secret::new(),
    };
    effect(&shell, retry, &mut cx);
    cx.simulate_keystrokes("enter");
    frame(&mut cx);
    cx.simulate_keystrokes("tab tab tab tab tab");
    frame(&mut cx);
    cx.simulate_input("synthetic");
    cx.simulate_keystrokes("enter");
    frame(&mut cx);
    let auth = *recorder.find("35").last().expect("the card submits");
    recorder.answer(auth, 0, "");
    cx.run_until_parked();
    let info = *recorder.find("info").last().unwrap();
    recorder.answer(info, 0, "local path: /fixture/mounted\n");
    frame(&mut cx);
    assert_eq!(place(&shell, &mut cx), "/fixture/mounted");
}

/// An empty strip sends no query, and a query typed later leaves the strip in the same mode.
#[gpui::test]
fn network_seat_a_search_outranks_a_late_reply_before_and_after_typing(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
    let start = place(&shell, &mut cx);
    let typing = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().search.owner.typing()
        })
    };
    let refused = |asked: u64, cx: &mut VisualTestContext| {
        let shares = Effect::Shares {
            uri: "smb://bare.test/".into(),
            label: "Bare".into(),
            names: vec!["share".into()],
            origin: asked,
        };
        effect(&shell, shares, cx);
        let covered = shell.read_with(cx, |shell, cx| {
            let network = shell.rail.as_ref().unwrap().network.as_ref().unwrap();
            network.shares.read(cx).model.open
        });
        assert!(!covered, "no server listing covers the search");
        effect(&shell, opened(asked), cx);
        assert_eq!(place(&shell, cx), start);
    };
    let asked = origin(&shell, &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell.search_action("search", window, cx))
        })
    });
    assert!(typing(&mut cx), "the empty strip is open");
    refused(asked, &mut cx);
    assert!(typing(&mut cx), "the empty strip stays open");

    let asked = origin(&shell, &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let typed = crate::g2::file_search::StripKey::Text("a".into());
            shell.search_update(0, None, |search, host| search.key(typed, host), window, cx)
        })
    });
    refused(asked, &mut cx);
    assert!(typing(&mut cx), "the typed search stays open");
}

/// Recent lists over "/", so entering and leaving it there never shows in the pane's path.
#[gpui::test]
fn network_seat_leaving_recent_for_the_root_outranks_a_late_share(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
    // Only a landed Recent stands at "/" itself; one still loading stands over the folder below.
    go(&shell, "/", &mut cx);
    settle(&shell, "/", &mut cx);
    recent(&shell, &mut cx);
    settle(&shell, "/", &mut cx);
    let asked = origin(&shell, &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.step(0, Step::Up, window, cx).unwrap();
            assert!(!shell.panes[0].as_ref().unwrap().recent.on);
        })
    });
    effect(&shell, opened(asked), &mut cx);
    assert_eq!(place(&shell, &mut cx), "/");
}

/// The history an older click asked for lands after a newer share was asked for, which stays the last word.
#[gpui::test]
fn network_seat_a_share_asked_after_recent_survives_its_history(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
    shell.update(&mut cx, |shell, _| shell.place_chosen(0, true));
    let asked = origin(&shell, &mut cx);
    recent(&shell, &mut cx);
    effect(&shell, opened(asked), &mut cx);
    assert_eq!(place(&shell, &mut cx), "/fixture/late");
}

#[path = "network_recent_tests.rs"]
mod recent_tests;
