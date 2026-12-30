//! #305 and #265 consumer proof on the production Shell: Edit in Terminal hands the editor the names the card shows, and navigation answers around a rename.
use super::{
    gh_rename_proof_lane::{rooted, Lane},
    rename_tests::{close, draw, editing, ready, receive, sent, Lines},
    test_shell::{land_on, lists, open_root as open, row},
};
use crate::{
    backend::{Backend, Event as BackendEvent},
    state::Shell,
    window::u07_tests::press,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn names(n: usize) -> Vec<String> {
    (0..n).map(|at| format!("note{at:03}.txt")).collect()
}

// A listing taller than the list, marked with v on its first row, its last row and the row above it, the first one scrolled out.
fn marked(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext, Lines, Vec<String>) {
    let (shell, cx) = open(cx, "default");
    marks(shell, cx)
}

fn marks(
    shell: Entity<Shell>,
    mut cx: VisualTestContext,
) -> (Entity<Shell>, VisualTestContext, Lines, Vec<String>) {
    let first = shell.read_with(&cx, |shell, _| {
        let pending = shell.panes[0].as_ref().unwrap().pane.swap.pending.as_ref();
        pending.unwrap().first
    });
    let all = names(first);
    let rows = all.iter().map(|name| row(name, false)).collect();
    land_on(&shell, &mut cx, 0, "/files", rows, first, 1);
    let (backend, lines) = Backend::test_lines();
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().backend = Some(backend)
    });
    for keys in ["v", "G", "v", "k", "v"] {
        cx.simulate_keystrokes(keys);
        draw(&mut cx);
    }
    let (selected, scroll, pitch) = shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let mut selected = host.selected.clone();
        selected.sort_unstable();
        let list = host.list.borrow();
        (selected, list.drawn.scroll_y, list.drawn.metrics.row)
    });
    assert_eq!(selected.len(), 3, "three rows are marked: {selected:?}");
    assert!(
        selected.contains(&0) && selected.contains(&(first - 1)),
        "{selected:?}"
    );
    assert!(
        scroll > pitch,
        "the first marked row is scrolled out of the list"
    );
    let picked = selected
        .iter()
        .map(|&at| format!("/files/{}", all[at]))
        .collect();
    (shell, cx, Box::new(lines), picked)
}

fn card_names(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Vec<String>> {
    shell.read_with(cx, |shell, _| {
        shell
            .rename
            .bulk
            .as_ref()
            .map(|open| open.card.names.clone())
    })
}

fn card_open(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |shell, cx| shell.card_holds_keyboard(cx))
}

// F2 on the marks asks their paths, and the backend's answer opens the card.
fn f2_card(shell: &Entity<Shell>, cx: &mut VisualTestContext, lines: &mut Lines, paths: &[String]) {
    cx.simulate_keystrokes("f2");
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.rename.paths),
        Some(0),
        "F2 asks the marked rows' paths"
    );
    let total = shell.read_with(cx, |s, _| s.panes[0].as_ref().unwrap().pane.held.total);
    assert_eq!(
        sent(lines),
        vec![format!(
            r#"{{"c":"paths","listing":1,"rows":[0,{},{}]}}"#,
            total - 2,
            total - 1
        )],
        "only the paths request precedes its answer"
    );
    receive(shell, cx, BackendEvent::Paths(paths.to_vec()));
    assert!(card_open(shell, cx), "the bulk card opens");
    draw(cx);
}

fn leaves(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .map(|path| path.rsplit('/').next().unwrap().to_string())
        .collect()
}

#[gpui::test]
fn gh305_enter_on_edit_in_terminal_hands_the_editor_the_shown_names(cx: &mut TestAppContext) {
    let lane = Lane::new();
    let (shell, mut cx, mut lines, paths) = marked(cx);
    f2_card(&shell, &mut cx, &mut lines, &paths);
    // Find "note", replace with "memo": the card shows the replaced names before Edit in Terminal.
    cx.simulate_input("note");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("memo");
    let shown = card_names(&shell, &mut cx).unwrap();
    assert!(
        shown.iter().all(|name| name.starts_with("memo")),
        "{shown:?}"
    );
    lane.reply(0, &["one.txt", "two.txt", "three.txt"]);
    // Replace, then the three name lines, then Edit in Terminal.
    for _ in 0..4 {
        cx.simulate_keystrokes("tab");
    }
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell
            .rename
            .bulk
            .as_ref()
            .unwrap()
            .card
            .focus),
        flea::ui_logic_open_with_properties::bulkrename::Stop::Edit
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(lane.launches(), 1, "Enter launched the editor once");
    assert_eq!(
        lane.captured(0).unwrap(),
        shown,
        "the editor got the names the card showed"
    );
    assert_eq!(
        card_names(&shell, &mut cx).unwrap(),
        ["one.txt", "two.txt", "three.txt"],
        "the editor's lines became the new names"
    );
    assert!(lane.scratch_left().is_empty(), "{:?}", lane.scratch_left());
    // Edit, Cancel, Rename: Right twice reaches Rename, and Enter sends the editor's names for the marked paths.
    cx.simulate_keystrokes("right right enter");
    let out = sent(&mut lines);
    let request = flea::ui_logic_open_with_properties::bulkrename::request(
        &paths,
        &["one.txt".into(), "two.txt".into(), "three.txt".into()],
    )
    .unwrap();
    assert_eq!(out, [request], "the rename carries the editor's names");
    close(&shell, &mut cx);
}

#[gpui::test]
fn gh305_cancel_and_reopen_hands_the_editor_fresh_names(cx: &mut TestAppContext) {
    let lane = Lane::new();
    let (shell, mut cx, mut lines, paths) = marked(cx);
    f2_card(&shell, &mut cx, &mut lines, &paths);
    cx.simulate_input("note");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("draft");
    cx.simulate_keystrokes("escape");
    assert!(!card_open(&shell, &mut cx), "Escape cancels the card");
    assert_eq!(
        sent(&mut lines),
        Vec::<String>::new(),
        "cancel sends nothing"
    );
    assert_eq!(lane.launches(), 0);
    f2_card(&shell, &mut cx, &mut lines, &paths);
    assert_eq!(
        card_names(&shell, &mut cx).unwrap(),
        leaves(&paths),
        "the reopened card starts from the old names"
    );
    for _ in 0..5 {
        cx.simulate_keystrokes("tab");
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(lane.launches(), 1);
    assert_eq!(
        lane.captured(0).unwrap(),
        leaves(&paths),
        "the editor gets the reopened card's names, not the cancelled draft"
    );
    // No reply file: the editor left the names as they were.
    assert_eq!(card_names(&shell, &mut cx).unwrap(), leaves(&paths));
    close(&shell, &mut cx);
}

#[gpui::test]
fn gh305_a_press_on_edit_in_terminal_hands_the_editor_the_shown_names(cx: &mut TestAppContext) {
    let lane = Lane::new();
    let (shell, cx) = rooted(cx);
    let (shell, mut cx, mut lines, paths) = marks(shell, cx);
    f2_card(&shell, &mut cx, &mut lines, &paths);
    cx.simulate_input("note");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("memo");
    let shown = card_names(&shell, &mut cx).unwrap();
    // A presented frame, which is the one debug_bounds reads.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked_with_frame();
    eprintln!(
        "GH305 POINTER card={:?} scrim={:?}",
        cx.debug_bounds("op3-card"),
        cx.debug_bounds("op3-bulkrename-scrim")
    );
    let bounds = cx
        .debug_bounds("op3-button-0")
        .expect("the card drew its Edit in Terminal button");
    let centre = bounds.center();
    press(
        &mut cx,
        &format!("{} {}", f32::from(centre.x), f32::from(centre.y)),
        1,
    );
    cx.run_until_parked();
    assert_eq!(
        lane.launches(),
        1,
        "a press on Edit in Terminal launched the editor"
    );
    assert_eq!(lane.captured(0).unwrap(), shown);
    assert!(
        card_open(&shell, &mut cx),
        "the card stays up over the editor"
    );
    close(&shell, &mut cx);
}

// A press beside the card closes it as Delete, Properties, Run and Open With close, and renames nothing.
#[gpui::test]
fn a_press_on_the_scrim_cancels_the_bulk_card(cx: &mut TestAppContext) {
    let _lane = Lane::new();
    let (shell, cx) = rooted(cx);
    let (shell, mut cx, mut lines, paths) = marks(shell, cx);
    f2_card(&shell, &mut cx, &mut lines, &paths);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked_with_frame();
    let scrim = cx
        .debug_bounds("op3-bulkrename-scrim")
        .expect("the scrim is drawn");
    let card = cx.debug_bounds("op3-card").expect("the card is drawn");
    press_at(
        &mut cx,
        card.origin + gpui::point(gpui::px(4.), gpui::px(4.)),
    );
    assert!(card_open(&shell, &mut cx), "a press on the card keeps it");
    // S12C-2's point, low on the left, where the listing's rows lie under the scrim.
    let at = scrim.origin + gpui::point(scrim.size.width * 0.06, scrim.size.height * 0.9);
    assert!(!card.contains(&at), "the press lands beside the card");
    let before = cursor(&shell, &mut cx);
    press_at(&mut cx, at);
    assert!(!card_open(&shell, &mut cx), "the scrim press cancels");
    assert_eq!(card_names(&shell, &mut cx), None, "the card is gone");
    assert_eq!(sent(&mut lines), Vec::<String>::new(), "renames nothing");
    assert_eq!(
        cursor(&shell, &mut cx),
        before,
        "the press does nothing else"
    );
    cx.simulate_keystrokes("k");
    cx.run_until_parked();
    assert_ne!(
        cursor(&shell, &mut cx),
        before,
        "keys go back to the listing"
    );
}

fn press_at(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    press(cx, &format!("{} {}", f32::from(at.x), f32::from(at.y)), 1);
}

fn cursor(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.cursor)
}

// Rename is drawn disabled while no name has changed, so a click on it must leave the focus where it was.
#[gpui::test]
fn gh305_a_click_on_a_disabled_rename_leaves_the_focus_put(cx: &mut TestAppContext) {
    let lane = Lane::new();
    let (shell, cx) = rooted(cx);
    let (shell, mut cx, mut lines, paths) = marks(shell, cx);
    f2_card(&shell, &mut cx, &mut lines, &paths);
    let focus = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            shell.rename.bulk.as_ref().unwrap().card.focus
        })
    };
    assert_eq!(
        focus(&shell, &mut cx),
        flea::ui_logic_open_with_properties::bulkrename::Stop::Find
    );
    // A presented frame, which is the one debug_bounds reads.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked_with_frame();
    let bounds = cx
        .debug_bounds("op3-button-2")
        .expect("the card drew its Rename button");
    let centre = bounds.center();
    press(
        &mut cx,
        &format!("{} {}", f32::from(centre.x), f32::from(centre.y)),
        1,
    );
    cx.run_until_parked();
    assert_eq!(
        focus(&shell, &mut cx),
        flea::ui_logic_open_with_properties::bulkrename::Stop::Find,
        "a click on the disabled Rename moved the focus"
    );
    assert_eq!(
        sent(&mut lines),
        Vec::<String>::new(),
        "no rename request went out"
    );
    assert_eq!(lane.launches(), 0);
    assert!(card_open(&shell, &mut cx), "the card stays up");
    close(&shell, &mut cx);
}

#[path = "gh_rename_navigation_tests.rs"]
mod navigation;
