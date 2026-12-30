//! A re-list still waiting for its marks' names when the view turns back or a search opens: it never ends that search.
use super::*;

/// A's open mark clicked with the setting off, so the close waits for the marked row's name.
fn close_waits_for_a_name(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext, Served) {
    let (shell, mut cx, served) = marked_past_the_window(cx);
    click_mark(&shell, &mut cx, 0);
    asked_for_names();
    (shell, cx, served)
}

/// f, the late names, then i: the query is answered, and nothing listed the folder under its session.
fn finds_the_child(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    served: &mut Served,
) -> Vec<String> {
    key(cx, "f");
    wire(shell, cx, &[PATHS.into()]);
    key(cx, "i");
    let lines = sent();
    let asked = asks(&lines);
    assert!(
        asked.ends_with(&["searchopen".into(), "searchquery".into()]),
        "{lines:?}"
    );
    served.serve(shell, cx, &lines);
    stands(shell, cx, &["A/inside.txt"], &[]);
    let answered = shell.read_with(cx, |shell, _| {
        let session = &shell.panes[0].as_ref().unwrap().search.owner.session;
        (session.answered == session.r#gen, session.total)
    });
    assert_eq!(answered, (true, 1), "the typed generation is answered");
    lines
}

fn no_names_owed(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.read_with(cx, |shell, _| {
        let gate = shell.panes[0].as_ref().unwrap().nav.gate;
        assert!(!gate.paths_pending && gate.paths_orphans == 0, "{gate:?}");
    });
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext, step: crate::window::navigate::Step) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell.step(0, step, window, cx).unwrap());
        })
    });
}

#[gpui::test]
fn outline_a_view_turned_back_before_its_names_leaves_a_search_alone(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = grid_waits_for_a_name(cx);
    key(&mut cx, "ctrl-1");
    assert_eq!(view(&shell, &mut cx), View::List);
    let lines = finds_the_child(&shell, &mut cx, &mut served);
    assert_eq!(asks(&lines), ["searchopen", "searchquery"], "{lines:?}");

    key(&mut cx, "escape");
    let lines = sent();
    asked_once(&lines, "list");
    let later = served.serve(&shell, &mut cx, &lines);
    assert!(undo_then_list(&later).is_empty(), "{later:?}");
    assert_eq!(view(&shell, &mut cx), View::List);
    tops(&shell, &mut cx, &["A", "A/inside.txt"], &["A"]);
    no_names_owed(&shell, &mut cx);
}

#[gpui::test]
fn outline_a_close_waiting_for_a_name_goes_ahead_of_a_search(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = close_waits_for_a_name(cx);
    let lines = finds_the_child(&shell, &mut cx, &mut served);
    let asked = asks(&lines);
    assert_eq!(asked, ["outline", "searchopen", "searchquery"], "{lines:?}");
    let close = outlines(&lines)[0];
    assert!(close.contains(r#""rows":[0],"open":false"#), "{close}");
    assert!(close.ends_with(r#","defer":true}"#), "{close}");

    key(&mut cx, "escape");
    let lines = sent();
    asked_once(&lines, "list");
    let later = served.serve(&shell, &mut cx, &lines);
    assert!(undo_then_list(&later).is_empty(), "{later:?}");
    tops(&shell, &mut cx, &["A"], &[]);
    no_names_owed(&shell, &mut cx);
}

// No results replaced the rows, so the exit itself lists nothing and the close still owes its list.
#[gpui::test]
fn outline_a_close_behind_a_strip_left_empty_is_drawn_once_it_closes(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = close_waits_for_a_name(cx);
    key(&mut cx, "f");
    wire(&shell, &mut cx, &[PATHS.into()]);
    let lines = sent();
    assert_eq!(asks(&lines), ["outline", "searchopen"], "{lines:?}");
    served.serve(&shell, &mut cx, &lines);
    key(&mut cx, "escape");
    asked_for_names();
    wire(&shell, &mut cx, &[PATHS.into()]);
    let lines = sent();
    assert!(asked_once(&lines, "outline").0.starts_with(LIST));
    let later = served.serve(&shell, &mut cx, &lines);
    assert!(undo_then_list(&later).is_empty(), "{later:?}");
    tops(&shell, &mut cx, &["A"], &[]);
    no_names_owed(&shell, &mut cx);
}

#[gpui::test]
fn outline_a_view_chosen_behind_a_waiting_close_follows_it(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = close_waits_for_a_name(cx);
    key(&mut cx, "ctrl-3");
    wire(&shell, &mut cx, &[PATHS.into()]);
    let lines = sent();
    let close = asked_once(&lines, "outline").0;
    assert!(close.contains(r#""rows":[0],"open":false"#), "{close}");
    assert!(!close.contains("defer"), "{close}");
    let lines = served.serve(&shell, &mut cx, &lines);
    assert!(undo_then_list(&lines).is_empty(), "{lines:?}");
    tops(&shell, &mut cx, &["A"], &[]);

    // The marked file is gone, and with that answered the mode takes its turn.
    let ask = lines.iter().find(|line| command(line) == "locate").unwrap();
    let id = flea::json::field_usize(ask, "id").unwrap();
    let gone = format!(r#"{{"t":"located","directory":"/","id":{id},"matches":[],"ok":true}}"#);
    wire(&shell, &mut cx, &[gone]);
    let lines = sent();
    assert!(asked_once(&lines, "outline").0.starts_with(GRID));
    served.serve(&shell, &mut cx, &lines);
    tops(&shell, &mut cx, &["A"], &[]);
    no_names_owed(&shell, &mut cx);
}

// The reload took the view's place before the view turned back, so it is not the view's to drop.
#[gpui::test]
fn outline_a_view_turned_back_keeps_a_reload_asked_after_it(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = grid_waits_for_a_name(cx);
    step(&shell, &mut cx, crate::window::navigate::Step::Reload);
    key(&mut cx, "ctrl-1");
    wire(&shell, &mut cx, &[PATHS.into()]);
    asked_for_names();
    wire(&shell, &mut cx, &[PATHS.into()]);
    let lines = sent();
    asked_once(&lines, "list");
    served.serve(&shell, &mut cx, &lines);
    tops(&shell, &mut cx, &["A", "A/inside.txt"], &["A"]);
    no_names_owed(&shell, &mut cx);
}

// The view took the place of a re-read already waiting, so turning back owes the folder that list.
#[gpui::test]
fn outline_a_view_turned_back_still_pays_the_reread_it_replaced(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = marked_past_the_window(cx);
    step(&shell, &mut cx, crate::window::navigate::Step::Reread);
    asked_for_names();
    key(&mut cx, "ctrl-3");
    key(&mut cx, "ctrl-1");
    wire(&shell, &mut cx, &[PATHS.into()]);
    asked_for_names();
    wire(&shell, &mut cx, &[PATHS.into()]);
    let lines = sent();
    assert!(asked_once(&lines, "outline").0.starts_with(LIST));
    served.serve(&shell, &mut cx, &lines);
    tops(&shell, &mut cx, &["A", "A/inside.txt"], &["A"]);
    no_names_owed(&shell, &mut cx);
}
