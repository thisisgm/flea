//! An open already sent when the setting goes off is taken back, and what had settled stays.
use super::super::test_shell::{asked_on, land_on, open_with};
use super::*;
use crate::backend::Event as BackendEvent;

const UNDO: &str = r#"{"c":"outline","undo":true}"#;

/// The listing the open asked for: A and its child beside B, which was open before.
fn both_open() -> Vec<flea::protocol::RowFacts> {
    let mut folder = row("A", true);
    folder.open = true;
    let mut child = row("A/late.txt", false);
    child.depth = 1;
    let mut rows = vec![folder, child];
    rows.extend(opened().into_iter().skip(1));
    rows
}

/// The backend's answer to an undo, which every listing line before it predates.
fn undone(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let line = r#"{"t":"outlineundone"}"#.to_owned();
            shell.receive(side, BackendEvent::Producer(line), window, cx);
        })
    });
}

/// The backend's note ahead of a listing: the opens it drew by id, and the listings the others were asked from.
fn drew(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    side: usize,
    listing: usize,
    drawn: &str,
    left: &str,
) {
    let line =
        format!(r#"{{"t":"outlinedrew","listing":{listing},"drawn":[{drawn}],"left":[{left}]}}"#);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(side, BackendEvent::Producer(line), window, cx);
        })
    });
}

fn open_rows(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) -> Vec<String> {
    shell.read_with(cx, |shell, _| {
        let held = &shell.panes[side].as_ref().unwrap().pane.held;
        held.rows
            .iter()
            .filter(|row| row.open)
            .map(|row| row.name.clone())
            .collect()
    })
}

fn command(line: &str) -> String {
    flea::json::field_str(line, "c").unwrap_or_default()
}

fn undo_then_list(lines: &[String]) -> Vec<&String> {
    lines
        .iter()
        .filter(|line| matches!(command(line).as_str(), "outline" | "list"))
        .collect()
}

#[gpui::test]
fn outline_off_takes_back_an_open_whose_listing_is_still_out(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", opened(), 1);
    sent();
    click_mark(&shell, &mut cx, 0);
    let lines = sent();
    assert_eq!(outlines(&lines).len(), 1, "{lines:?}");
    assert!(
        outlines(&lines)[0].contains(r#""rows":[0],"open":true"#),
        "{lines:?}"
    );

    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    let asked = undo_then_list(&lines);
    assert_eq!(asked.len(), 2, "the undo, then the folder again: {lines:?}");
    assert_eq!(asked[0], UNDO);
    assert_eq!(command(asked[1]), "list");
    assert_eq!(
        flea::json::field_str(asked[1], "path").as_deref(),
        Some("/files")
    );

    // The withheld answer to the open arrives late and draws nothing.
    drew(&shell, &mut cx, 0, 2, "1", "");
    land(&shell, &mut cx, "/files", both_open(), 2);
    assert_eq!(open_rows(&shell, &mut cx, 0), ["B"], "A never opens");
    assert!(
        outlines(&sent()).is_empty(),
        "nothing dropped settles an open"
    );
    undone(&shell, &mut cx, 0);
    land(&shell, &mut cx, "/files", opened(), 3);
    assert_eq!(open_rows(&shell, &mut cx, 0), ["B"]);
    shell.read_with(&cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert!(!pane.busy() && pane.held.listing == 3, "the relist lands");
    });

    sent();
    key(&mut cx, "f5");
    let lines = sent();
    let asked = undo_then_list(&lines);
    assert_eq!(asked.len(), 1, "a refresh is a plain list: {lines:?}");
    assert_eq!(command(asked[0]), "list");
    land(&shell, &mut cx, "/files", opened(), 4);
    assert_eq!(open_rows(&shell, &mut cx, 0), ["B"]);

    sent();
    click_mark(&shell, &mut cx, 1);
    let lines = sent();
    assert_eq!(outlines(&lines).len(), 1, "{lines:?}");
    assert!(
        outlines(&lines)[0].contains(r#""rows":[1],"open":false"#),
        "B still closes: {lines:?}"
    );
}

#[gpui::test]
fn outline_off_leaves_an_open_that_landed(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", opened(), 1);
    click_mark(&shell, &mut cx, 0);
    sent();
    drew(&shell, &mut cx, 0, 2, "1", "");
    land(&shell, &mut cx, "/files", both_open(), 2);
    assert_eq!(open_rows(&shell, &mut cx, 0), ["A", "B"]);
    assert_eq!(outlines(&sent()), [r#"{"c":"outline","settle":[1]}"#]);
    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    assert!(undo_then_list(&lines).is_empty(), "{lines:?}");
    click_mark(&shell, &mut cx, 0);
    let lines = sent();
    assert!(
        outlines(&lines)[0].contains(r#""rows":[0],"open":false"#),
        "{lines:?}"
    );
}

#[gpui::test]
fn outline_off_takes_back_an_open_in_a_folder_left_before_it_landed(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", opened(), 1);
    click_mark(&shell, &mut cx, 0);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let step = crate::window::navigate::Step::Open("/other".into());
            shell.step(0, step, window, cx).unwrap();
        })
    });
    sent();
    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    assert_eq!(
        undo_then_list(&lines),
        [UNDO],
        "the folder on its way is not asked for twice"
    );
    // Its answer was on the way first, and is not the one taken back.
    land(&shell, &mut cx, "/other", vec![row("end.txt", false)], 3);
    undone(&shell, &mut cx, 0);
    shell.read_with(&cx, |shell, _| {
        assert_eq!(shell.panes[0].as_ref().unwrap().pane.held.listing, 3);
    });
}

#[gpui::test]
fn outline_off_takes_back_an_open_in_each_dual_pane(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_with(cx, r#""keys":"default","view":"dual""#, None);
    let paths = [0, 1].map(|side| asked_on(&shell, &mut cx, side));
    for (side, path) in paths.iter().enumerate() {
        land_on(&shell, &mut cx, side, path, opened(), 4, 1);
    }
    sent();
    // An open sent from List is still out when both panes show.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            for (side, path) in paths.iter().enumerate() {
                let host = shell.panes[side].as_mut().unwrap();
                host.outline_request = Some(crate::window::outline::Request {
                    folder: path.clone(),
                    line: r#"{"c":"outline","rows":[0],"open":true,"listing":1,"first":350}"#
                        .into(),
                    mode: false,
                    open: true,
                });
                assert!(host
                    .nav
                    .reread(&mut host.pane, &host.selected, false, false));
                shell.run_navigation(side, window, cx);
            }
        })
    });
    let lines = sent();
    assert_eq!(outlines(&lines).len(), 2, "{lines:?}");
    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    let asked: Vec<String> = undo_then_list(&lines)
        .into_iter()
        .map(|line| command(line))
        .collect();
    assert_eq!(asked, ["outline", "list", "outline", "list"], "{lines:?}");
    for (side, path) in paths.iter().enumerate() {
        land_on(&shell, &mut cx, side, path, both_open(), 6, 2);
        assert_eq!(open_rows(&shell, &mut cx, side), ["B"], "side {side}");
        undone(&shell, &mut cx, side);
        land_on(&shell, &mut cx, side, path, opened(), 4, 3);
        assert_eq!(open_rows(&shell, &mut cx, side), ["B"], "side {side}");
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[path = "outline_undo_nested_tests.rs"]
mod nested;

#[path = "outline_undo_recent_tests.rs"]
mod recent;
