//! A view switch beside a search strip, a history or a refused sort: it waits for the folder, and it is never lost.
use super::*;

const PATHS: &str = r#"{"t":"paths","paths":["/z.txt"]}"#;

fn set_view(shell: &Entity<Shell>, cx: &mut VisualTestContext, view: View) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.set_view(view, window, cx)));
    cx.run_until_parked();
}

/// What a strip and the lists around it ask for, in order.
fn asks(lines: &[String]) -> Vec<String> {
    let kinds = ["list", "listpaths", "outline", "searchopen", "searchquery"];
    let mut asks: Vec<String> = lines.iter().map(|line| command(line)).collect();
    asks.retain(|kind| kinds.contains(&kind.as_str()));
    asks
}

fn searching(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().search.owner.active()
    })
}

/// A opened and settled at "/", the setting off, then Grid.
fn flat_in_grid(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext, Served) {
    let (shell, mut cx, mut served) = settled_then_off(cx);
    served.press(&shell, &mut cx, "ctrl-3");
    stands(&shell, &mut cx, &["A"], &[]);
    (shell, cx, served)
}

/// Back in List, the child A held open is drawn again.
fn list_restores_the_child(shell: &Entity<Shell>, cx: &mut VisualTestContext, served: &mut Served) {
    served.press(shell, cx, "ctrl-1");
    tops(shell, cx, &["A", "A/inside.txt"], &["A"]);
}

/// The same as `stands`, for the folder's own rows above the plain files that make it long.
fn tops(shell: &Entity<Shell>, cx: &mut VisualTestContext, names: &[&str], open: &[&str]) {
    shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert!(!pane.busy(), "the answer lands");
        let held = pane.held.rows.iter().map(|row| row.name.as_str());
        let own: Vec<&str> = held.filter(|name| !name.starts_with('z')).collect();
        assert_eq!(own, names);
    });
    assert_eq!(open_rows(shell, cx, 0), open);
}

// The strip opens over the folder's own rows, so a mode sent there would list them again and end the session.
#[gpui::test]
fn outline_kinds_turned_in_an_empty_strip_keep_its_session(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = flat_in_grid(cx);
    key(&mut cx, "f");
    key(&mut cx, "ctrl-g");
    assert_eq!(view(&shell, &mut cx), View::List);
    key(&mut cx, "ctrl-g");
    assert_eq!(view(&shell, &mut cx), View::Grid);
    key(&mut cx, "i");
    let lines = sent();
    assert_eq!(asks(&lines), ["searchopen", "searchquery"], "{lines:?}");
    served.serve(&shell, &mut cx, &lines);
    stands(&shell, &mut cx, &["A/inside.txt"], &[]);

    key(&mut cx, "escape");
    let lines = sent();
    asked_once(&lines, "list");
    let later = serve_behind_mark(&mut served, &shell, &mut cx, &lines);
    assert!(undo_then_list(&later).is_empty(), "{later:?}");
    assert!(!searching(&shell, &mut cx) && view(&shell, &mut cx) == View::Grid);
    stands(&shell, &mut cx, &["A"], &[]);
    list_restores_the_child(&shell, &mut cx, &mut served);
}

#[gpui::test]
fn outline_contents_opened_and_left_empty_lists_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = flat_in_grid(cx);
    let landed = at(&shell, &mut cx);
    key(&mut cx, "ctrl-g");
    assert_eq!(view(&shell, &mut cx), View::List);
    key(&mut cx, "escape");
    assert!(!searching(&shell, &mut cx) && view(&shell, &mut cx) == View::Grid);
    let lines = sent();
    assert!(undo_then_list(&lines).is_empty(), "{lines:?}");
    assert!(served.serve(&shell, &mut cx, &lines).is_empty());
    assert_eq!(at(&shell, &mut cx), landed);
    stands(&shell, &mut cx, &["A"], &[]);
    list_restores_the_child(&shell, &mut cx, &mut served);
}

#[gpui::test]
fn outline_a_view_chosen_over_an_empty_strip_goes_once_it_closes(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = settled_then_off(cx);
    key(&mut cx, "f");
    set_view(&shell, &mut cx, View::Grid);
    let lines = sent();
    assert_eq!(asks(&lines), ["searchopen"], "{lines:?}");
    key(&mut cx, "escape");
    let lines = sent();
    assert!(asked_once(&lines, "outline").0.starts_with(GRID));
    let later = serve_behind_mark(&mut served, &shell, &mut cx, &lines);
    assert!(undo_then_list(&later).is_empty(), "{later:?}");
    stands(&shell, &mut cx, &["A"], &[]);
}

// The strip gives way to a step that has nowhere to go, so no listing lands to send the mode.
#[gpui::test]
fn outline_a_view_chosen_over_a_strip_survives_a_step_that_lists_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = settled_then_off(cx);
    key(&mut cx, "f");
    set_view(&shell, &mut cx, View::Grid);
    sent();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let step = crate::window::navigate::Step::Forward;
            assert!(!shell.step(0, step, window, cx).unwrap());
        })
    });
    assert!(!searching(&shell, &mut cx));
    let lines = sent();
    assert!(asked_once(&lines, "outline").0.starts_with(GRID));
    served.serve(&shell, &mut cx, &lines);
    stands(&shell, &mut cx, &["A"], &[]);
}

#[gpui::test]
fn outline_a_view_chosen_over_results_follows_the_folder_they_leave_for(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = settled_then_off(cx);
    key(&mut cx, "f");
    key(&mut cx, "i");
    let lines = sent();
    served.serve(&shell, &mut cx, &lines);
    stands(&shell, &mut cx, &["A/inside.txt"], &[]);
    set_view(&shell, &mut cx, View::Grid);
    let lines = sent();
    assert!(undo_then_list(&lines).is_empty(), "{lines:?}");
    key(&mut cx, "escape");
    let lines = sent();
    asked_once(&lines, "list");
    let later = serve_behind_mark(&mut served, &shell, &mut cx, &lines);
    assert!(asked_once(&later, "outline").0.starts_with(GRID));
    assert_eq!(at(&shell, &mut cx), ("/".into(), served.listing, false));
    stands(&shell, &mut cx, &["A"], &[]);
}

/// A long root with A open and a row marked past the window, so any re-list first waits for that row's name.
fn marked_past_the_window(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext, Served) {
    let (shell, mut cx, mut served) = settled_then_off(cx);
    served.more = 900;
    served.visit(&shell, &mut cx, "/files");
    served.visit(&shell, &mut cx, "/");
    shell.update(&mut cx, |shell, _| {
        *shell.panes[0].as_mut().unwrap().selected = vec![800];
    });
    sent();
    (shell, cx, served)
}

/// Nothing but the names was asked for.
fn asked_for_names() {
    let lines = sent();
    assert!(lines.iter().any(|line| command(line) == "paths"));
    assert!(undo_then_list(&lines).is_empty(), "{lines:?}");
}

fn grid_waits_for_a_name(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext, Served) {
    let (shell, mut cx, served) = marked_past_the_window(cx);
    key(&mut cx, "ctrl-3");
    asked_for_names();
    (shell, cx, served)
}

#[gpui::test]
fn outline_back_from_a_pending_recent_lists_its_folder(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = grid_waits_for_a_name(cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.recent_open(0, Vec::new(), window, cx))
    });
    let recent = sent();
    assert_eq!(asks(&recent), ["listpaths"], "{recent:?}");
    wire(&shell, &mut cx, &[PATHS.into()]);
    let lines = sent();
    assert!(undo_then_list(&lines).is_empty(), "{lines:?}");

    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let step = crate::window::navigate::Step::Back;
            assert!(shell.step(0, step, window, cx).unwrap());
        })
    });
    let back = sent();
    // Recent's own pair is late, and nothing asks for it any more.
    let late = served.answers(&recent);
    wire(&shell, &mut cx, &late);
    let later = served.serve(&shell, &mut cx, &back);
    assert_eq!(at(&shell, &mut cx), ("/".into(), served.listing, false));
    asked_once(&back, "list");
    assert!(asked_once(&later, "outline").0.starts_with(GRID));
    tops(&shell, &mut cx, &["A"], &[]);
    list_restores_the_child(&shell, &mut cx, &mut served);
}

#[gpui::test]
fn outline_a_view_still_waiting_for_a_name_yields_to_a_strip(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = grid_waits_for_a_name(cx);
    key(&mut cx, "f");
    wire(&shell, &mut cx, &[PATHS.into()]);
    key(&mut cx, "i");
    let lines = sent();
    assert_eq!(asks(&lines), ["searchopen", "searchquery"], "{lines:?}");
    served.serve(&shell, &mut cx, &lines);
    stands(&shell, &mut cx, &["A/inside.txt"], &[]);
    key(&mut cx, "escape");
    let lines = sent();
    let later = served.serve(&shell, &mut cx, &lines);
    assert!(asked_once(&later, "outline").0.starts_with(GRID));
    tops(&shell, &mut cx, &["A"], &[]);
}

// A refused sort answers no pair, so no landing follows it.
#[gpui::test]
fn outline_a_view_chosen_behind_a_sort_goes_once_the_sort_is_refused(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = settled_then_off(cx);
    sort_reverse(&shell, &mut cx);
    key(&mut cx, "ctrl-3");
    let lines = sent();
    assert!(undo_then_list(&lines).is_empty(), "{lines:?}");
    let refused = r#"{"t":"error","where":"sort","path":"/","msg":"Input/output error"}"#;
    wire(&shell, &mut cx, &[refused.into()]);
    let lines = sent();
    assert!(asked_once(&lines, "outline").0.starts_with(GRID));
    served.serve(&shell, &mut cx, &lines);
    assert_eq!(at(&shell, &mut cx), ("/".into(), served.listing, false));
    stands(&shell, &mut cx, &["A"], &[]);
    list_restores_the_child(&shell, &mut cx, &mut served);
}

#[path = "outline_view_names_tests.rs"]
mod names;
