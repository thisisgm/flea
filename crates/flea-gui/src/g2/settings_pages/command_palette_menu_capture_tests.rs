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
        let (shell, cx, mut sent) = fixture(files, marked, cx);
        open(cx);
        let opened = sent();
        let snapshot = id_of(asked(&opened, "snapshot").first().expect("a snapshot"));
        assert!(
            !offered(&rows(&shell, cx), action, ""),
            "{action} waits for its facts; the open palette does not"
        );
        for reply in opened.iter().filter_map(|line| answer(line, kinds)) {
            receive(&shell, cx, &reply);
        }
        assert!(offered(&rows(&shell, cx), action, ""), "{action} arrives");
        settle(&shell, cx, &mut sent, kinds);
        run(&shell, cx, action, "");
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
    let (shell, cx, mut sent) = fixture(&[("a.txt", FILE)], &[], cx);
    open(cx);
    let opened = sent();
    run(&shell, cx, "permissions", "");
    assert!(asked(&sent(), "validate").is_empty(), "no snapshot yet");
    let snapshot = asked(&opened, "snapshot")[0];
    receive(&shell, cx, &answer(snapshot, "33188").unwrap());
    let lines = sent();
    let checks = asked(&lines, "validate");
    assert_eq!(checks.len(), 1, "{lines:?}");
    assert!(has(checks[0], "action", "permissions"));
}

#[gpui::test]
fn the_open_palette_rests_and_closing_it_lets_the_capture_go(cx: &mut TestAppContext) {
    let (shell, cx, mut sent) = fixture(&[("run.sh", FILE)], &[], cx);
    open(cx);
    let lines = settle(&shell, cx, &mut sent, "33188");
    let id = id_of(asked(&lines, "snapshot")[0]);
    shell.read_with(cx, |shell, _| {
        assert!(shell.palette_captured(), "drawing keeps the capture");
        assert!(!shell.menu_opened(), "no menu draws under the palette");
        assert!(shell.panes[0].as_ref().unwrap().nav.gate.menu_open);
    });
    cx.executor().advance_clock(Duration::from_secs(5));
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
    shell.read_with(cx, |shell, _| {
        assert!(shell.menu.captured.is_none() && !shell.menu.from_sheet);
        assert!(!shell.panes[0].as_ref().unwrap().nav.gate.menu_open);
        assert_eq!(shell.keyboard.context, flea::keys::Context::Listing);
    });
}

#[gpui::test]
fn a_refused_capture_is_quiet_and_is_taken_again_only_for_a_new_listing(cx: &mut TestAppContext) {
    let (shell, cx, mut sent) = fixture(&[("a.txt", FILE)], &[], cx);
    open(cx);
    let id = id_of(asked(&sent(), "snapshot")[0]);
    let before = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().status.clone()
    });
    receive(
        &shell,
        cx,
        &format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":false,"error":"Selected item changed"}}"#
        ),
    );
    let clip = r#"{"t":"clip","op":"changed","clip":"copy","paths":["/other/a"],"token":"T1"}"#;
    receive(&shell, cx, clip);
    assert!(asked(&sent(), "snapshot").is_empty(), "no retry loop");
    assert!(
        offered(&rows(&shell, cx), "permissions", ""),
        "the listing's own rows stay"
    );
    shell.update(cx, |shell, _| {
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
    receive(&shell, cx, clip);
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
            window.draw(cx).clear(cx);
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
