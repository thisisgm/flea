//! What the palette asks for its capture, what a choice does with it, and when it lets it go.
use super::*;
use gpui::AppContext;
use std::time::Duration;

/// Files, marks, backend kinds and the choice to run.
type Case<'a> = (&'a [(&'a str, u32)], &'a [usize], &'a str, &'a str);

#[gpui::test]
fn make_executable_and_compare_run_on_the_capture_the_palette_opened_with(cx: &mut TestAppContext) {
    let cases: [Case; 2] = [
        (&[("run.sh", FILE)], &[], "33188", "makeExecutable"),
        (
            &[("a.txt", FILE), ("b.txt", FILE)],
            &[0, 1],
            "33188,33188",
            "compare",
        ),
    ];
    for (files, marked, kinds, action) in cases {
        let (shell, mut cx, mut sent) = fixture(files, marked, cx);
        open(&mut cx);
        let opened = sent();
        let snapshot = id_of(asked(&opened, "snapshot").first().expect("a snapshot"));
        assert!(
            !offered(&rows(&shell, &mut cx), action, ""),
            "{action} waits for its facts; the open palette does not"
        );
        for reply in opened.iter().filter_map(|line| answer(line, kinds)) {
            receive(&shell, &mut cx, &reply);
        }
        assert!(
            offered(&rows(&shell, &mut cx), action, ""),
            "{action} arrives"
        );
        settle(&shell, &mut cx, &mut sent, kinds);
        run(&shell, &mut cx, action, "");
        let lines = sent();
        assert!(
            asked(&lines, "snapshot").is_empty() && asked(&lines, "close").is_empty(),
            "the choice keeps the palette's own capture: {lines:?}"
        );
        let checks = asked(&lines, "validate");
        assert_eq!(checks.len(), 1, "{lines:?}");
        assert!(has(checks[0], "action", action) && id_of(checks[0]) == snapshot);
    }
}

#[gpui::test]
fn a_choice_made_before_the_facts_land_waits_for_them(cx: &mut TestAppContext) {
    let (shell, mut cx, mut sent) = fixture(&[("a.txt", FILE)], &[], cx);
    open(&mut cx);
    let opened = sent();
    run(&shell, &mut cx, "permissions", "");
    assert!(asked(&sent(), "validate").is_empty(), "no snapshot yet");
    let snapshot = asked(&opened, "snapshot")[0];
    receive(&shell, &mut cx, &answer(snapshot, "33188").unwrap());
    let lines = sent();
    let checks = asked(&lines, "validate");
    assert_eq!(checks.len(), 1, "{lines:?}");
    assert!(has(checks[0], "action", "permissions"));
}

#[gpui::test]
fn the_open_palette_rests_and_closing_it_lets_the_capture_go(cx: &mut TestAppContext) {
    let (shell, mut cx, mut sent) = fixture(&[("run.sh", FILE)], &[], cx);
    open(&mut cx);
    let lines = settle(&shell, &mut cx, &mut sent, "33188");
    let id = id_of(asked(&lines, "snapshot")[0]);
    shell.read_with(&cx, |shell, _| {
        assert!(shell.palette_captured(), "drawing keeps the capture");
        assert!(!shell.menu_opened(), "no menu draws under the palette");
        assert!(shell.panes[0].as_ref().unwrap().nav.gate.menu_open);
    });
    cx.advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    let later = sent();
    let asks: Vec<_> = later
        .iter()
        .filter(|line| {
            ["menuaction", "formats", "shebang", "actions", "tagstates"]
                .iter()
                .any(|command| has(line, "c", command))
        })
        .collect();
    assert!(asks.is_empty(), "an idle palette asks nothing: {asks:?}");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    let lines = sent();
    assert_eq!(asked(&lines, "close").len(), 1, "{lines:?}");
    assert_eq!(id_of(asked(&lines, "close")[0]), id);
    shell.read_with(&cx, |shell, _| {
        assert!(shell.menu.captured.is_none() && !shell.menu.from_sheet);
        assert!(!shell.panes[0].as_ref().unwrap().nav.gate.menu_open);
        assert_eq!(shell.keyboard.context, flea::keys::Context::Listing);
    });
}

#[gpui::test]
fn a_refused_capture_is_quiet_and_is_taken_again_only_for_a_new_listing(cx: &mut TestAppContext) {
    let (shell, mut cx, mut sent) = fixture(&[("a.txt", FILE)], &[], cx);
    open(&mut cx);
    let id = id_of(asked(&sent(), "snapshot")[0]);
    let before = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().status.clone()
    });
    receive(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":false,"error":"Selected item changed"}}"#
        ),
    );
    let clip = r#"{"t":"clip","op":"changed","clip":"copy","paths":["/other/a"],"token":"T1"}"#;
    receive(&shell, &mut cx, clip);
    assert!(asked(&sent(), "snapshot").is_empty(), "no retry loop");
    assert!(
        offered(&rows(&shell, &mut cx), "permissions", ""),
        "the listing's own rows stay"
    );
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        assert_eq!(
            host.status, before,
            "nothing was chosen, so nothing is said"
        );
        let held = &host.pane.held;
        host.pane.held = std::rc::Rc::new(crate::list::pane::Held {
            listing: held.listing + 1,
            total: held.total,
            start: held.start,
            rows: held.rows.clone(),
        });
    });
    receive(&shell, &mut cx, clip);
    assert_eq!(asked(&sent(), "snapshot").len(), 1, "a new listing");
}

#[gpui::test]
fn a_drawn_window_keeps_the_capture_under_the_palette(cx: &mut TestAppContext) {
    let (backend, _lines) = Backend::test_lines();
    let window = cx.add_window(|_, cx| crate::window::root::Root {
        shell: cx.new(|cx| crate::state::tests::shell_with(backend, cx)),
    });
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx);
        })
        .unwrap();
    };
    draw(cx);
    window
        .update(cx, |root, window, cx| {
            root.shell
                .update(cx, |shell, cx| shell.open_palette(window, cx))
        })
        .unwrap();
    draw(cx);
    let kept = window
        .update(cx, |root, _, cx| root.shell.read(cx).palette_captured())
        .unwrap();
    assert!(
        kept,
        "the modal retires a drawn menu, never its own capture"
    );
}

/// Answers a menu delete's request `op` as the backend does.
fn deletion(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: usize, op: &str, rest: &str) {
    let line = format!(r#"{{"t":"menuaction","id":{id},"op":"{op}","ok":true{rest}}}"#);
    receive(shell, cx, &line);
}

const REVIEW: &str = r#","token":77,"count":1,"bytes":12"#;

#[gpui::test]
fn a_palette_opened_under_a_delete_review_takes_no_capture(cx: &mut TestAppContext) {
    for stale in [false, true] {
        let (shell, mut cx, mut sent) = fixture(&[("a.txt", FILE), ("b.txt", FILE)], &[], cx);
        cx.simulate_keystrokes("shift-delete");
        let id = id_of(asked(&sent(), "snapshot")[0]);
        if stale {
            deletion(&shell, &mut cx, id, "snapshot", r#","kinds":[33188]"#);
            deletion(&shell, &mut cx, id, "prepareDelete", REVIEW);
            cx.simulate_keystrokes("tab enter");
            assert_eq!(asked(&sent(), "delete").len(), 1);
            deletion(
                &shell,
                &mut cx,
                id,
                "delete",
                r#","stale":true,"error":"changed""#,
            );
            assert_eq!(asked(&sent(), "refreshDelete").len(), 1);
        }
        open(&mut cx);
        if !stale {
            deletion(&shell, &mut cx, id, "snapshot", r#","kinds":[33188]"#);
        }
        let lines = sent();
        assert!(
            asked(&lines, "snapshot").is_empty() && asked(&lines, "close").is_empty(),
            "the review keeps its snapshot: {lines:?}"
        );
        let review = if stale {
            "refreshDelete"
        } else {
            "prepareDelete"
        };
        deletion(&shell, &mut cx, id, review, REVIEW);
        let lines = sent();
        assert!(
            asked(&lines, "snapshot").is_empty() && asked(&lines, "close").is_empty(),
            "and its card: {lines:?}"
        );
    }
}

#[gpui::test]
fn a_palette_opened_over_a_running_delete_never_closes_that_deletes_menu(cx: &mut TestAppContext) {
    let (shell, mut cx, mut sent) = fixture(&[("a.txt", FILE), ("b.txt", FILE)], &[], cx);
    cx.simulate_keystrokes("shift-delete");
    let id = id_of(asked(&sent(), "snapshot")[0]);
    deletion(&shell, &mut cx, id, "snapshot", r#","kinds":[33188]"#);
    deletion(&shell, &mut cx, id, "prepareDelete", REVIEW);
    cx.simulate_keystrokes("tab enter");
    assert_eq!(asked(&sent(), "delete").len(), 1);
    open(&mut cx);
    let own = id_of(asked(&sent(), "snapshot")[0]);
    assert_ne!(own, id);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    let closed: Vec<_> = asked(&sent(), "close")
        .iter()
        .map(|line| id_of(line))
        .collect();
    assert_eq!(closed, [own]);
}

#[gpui::test]
fn a_late_look_into_a_zip_reaches_the_open_palette_and_no_drawn_menu(cx: &mut TestAppContext) {
    let look = r#"{"t":"flashimage","path":"/files/a.zip","kind":"zip","bytes":1024,"unpacked":4096,"known":true,"member":"a.iso"}"#;
    for palette in [true, false] {
        let (shell, mut cx, mut sent) = fixture(&[("a.zip", FILE)], &[], cx);
        if palette {
            open(&mut cx);
        } else {
            shell.update_in(&mut cx, |shell, window, cx| {
                shell.menu_keyboard_open(window, cx)
            });
        }
        settle(&shell, &mut cx, &mut sent, "33188");
        cx.advance_clock(Duration::from_millis(500));
        settle(&shell, &mut cx, &mut sent, "33188");
        let flash = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
            if palette {
                return offered(&rows(shell, cx), "flashDrive", "");
            }
            shell.read_with(cx, |shell, _| {
                assert!(shell.menu_opened(), "the menu is drawn");
                choices(&shell.menu_entries())
                    .iter()
                    .any(|(action, _)| action == "flashDrive")
            })
        };
        assert!(!flash(&shell, &mut cx), "the look is still out");
        receive(&shell, &mut cx, look);
        assert_eq!(flash(&shell, &mut cx), palette);
        if !palette {
            shell.update_in(&mut cx, |shell, window, cx| shell.retire_menu(window, cx));
        }
    }
}

#[gpui::test]
fn palette_waits_for_open_with_to_finish_before_snapshotting(cx: &mut TestAppContext) {
    let (shell, mut cx, mut sent) = fixture(&[("a.txt", FILE)], &[], cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.menu_keyboard_open(window, cx)
    });
    let lines = settle(&shell, &mut cx, &mut sent, "33188");
    let id = id_of(asked(&lines, "snapshot")[0]);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.menu_outcome(
            crate::g2::context_menus::menu::Outcome::Fire {
                action: "openWith".into(),
                leaf: "org.fixture.Editor".into(),
            },
            window,
            cx,
        );
    });
    let checks = sent();
    let request = asked(&checks, "validate")[0];
    let action = field_str(request, "action").unwrap();
    receive(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"validate","id":{id},"action":"{action}","ok":true,"paths":["/files/a.txt"]}}"#
        ),
    );
    let launched = sent();
    assert_eq!(asked(&launched, "openWith").len(), 1);
    open(&mut cx);
    let during = sent();
    assert!(
        asked(&during, "snapshot").is_empty(),
        "palette interrupted the launch: {during:?}"
    );
    assert!(asked(&during, "close").is_empty(), "{during:?}");

    let replies = shell.update_in(&mut cx, |shell, window, cx| {
        let host = shell.panes[0].as_mut().unwrap();
        let backend = host.backend.as_ref().unwrap();
        let replies = backend.replies.clone();
        let output = backend.test_output();
        host.reader = Some(Shell::backend_reader(0, host, replies, window, cx));
        output
    });
    let reply = format!(r#"{{"t":"menuaction","op":"openWith","id":{id},"ok":true}}"#);
    replies.try_send(Backend::test_reply_line(&reply)).unwrap();
    cx.run_until_parked();
    let after = sent();
    let operations: Vec<_> = after
        .iter()
        .filter(|line| has(line, "c", "menuaction"))
        .filter_map(|line| field_str(line, "op"))
        .collect();
    assert!(
        operations.starts_with(&["close".into(), "snapshot".into()]),
        "{after:?}"
    );
    assert_ne!(id_of(asked(&after, "snapshot")[0]), id);
}
