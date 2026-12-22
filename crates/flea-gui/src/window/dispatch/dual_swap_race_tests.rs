//! What the user does while a swap is on its way wins: a late answer neither moves nor restores a pane that went elsewhere.
use super::*;

#[gpui::test]
fn a_folder_still_out_is_the_one_that_swaps_and_the_one_back_returns_to(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    step(&shell, cx, 0, Step::Open("/next".into()));
    cx.simulate_keystrokes(KEY);
    lands(&shell, cx, 0, "/right");
    lands(&shell, cx, 1, "/next");
    let paths: Vec<_> = back(&shell, cx, 0)
        .into_iter()
        .map(|entry| entry.path)
        .collect();
    assert!(paths.ends_with(&["/left".into(), "/next".into()]));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_newer_left_folder_ends_the_swap(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    cx.simulate_keystrokes(KEY);
    step(&shell, cx, 0, Step::Open("/next".into()));
    lands(&shell, cx, 0, "/next");
    assert_eq!(asked(&shell, cx), ["/next", "/right"]);
    assert!(!swapping(&shell, cx));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_newer_right_folder_is_not_swapped_away(cx: &mut TestAppContext) {
    for opens in [false, true] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        let before = saved(&shell, cx);
        cx.simulate_keystrokes(KEY);
        step(&shell, cx, 1, Step::Open("/next".into()));
        lands(&shell, cx, 0, "/right");
        assert_eq!(asked(&shell, cx), ["/right", "/next"]);
        assert!(!swapping(&shell, cx));
        assert_eq!(saved(&shell, cx), before, "both panes still draw /right");
        if opens {
            lands(&shell, cx, 1, "/next");
            assert!(saved(&shell, cx).contains(r#""paths":["/right","/next"]"#));
        } else {
            refuses(&shell, cx, 1);
            assert_eq!(saved(&shell, cx), before);
        }
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn a_right_failure_leaves_a_left_pane_that_moved_on(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    cx.simulate_keystrokes(KEY);
    lands(&shell, cx, 0, "/right");
    step(&shell, cx, 0, Step::Open("/next".into()));
    refuses(&shell, cx, 1);
    assert_eq!(asked(&shell, cx), ["/next", "/right"]);
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_search_opened_on_the_right_meanwhile_keeps_its_folder(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 1);
    cx.simulate_keystrokes(KEY);
    cx.simulate_keystrokes("f n");
    lands(&shell, cx, 0, "/right");
    assert_eq!(asked(&shell, cx), ["/left", "/right"]);
    shell.read_with(cx, |shell, _| {
        let search = &shell.panes[1].as_ref().unwrap().search.owner;
        assert!(search.active() && !search.session.leaving);
    });
    assert!(!swapping(&shell, cx));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn another_tab_on_either_side_is_not_swapped(cx: &mut TestAppContext) {
    for side in [0, 1] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], side);
        cx.simulate_keystrokes(KEY);
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_tab(side, "/tab".into(), window, cx)
            })
        });
        lands(&shell, cx, side, "/tab");
        if side == 1 {
            lands(&shell, cx, 0, "/right");
        }
        assert_eq!(asked_on(&shell, cx, side), "/tab");
        assert_eq!(asked_on(&shell, cx, 1 - side), "/right");
        assert!(!swapping(&shell, cx));
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

fn leaves_and_returns(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for view in [View::List, View::Dual] {
        cx.update(|window, cx| shell.update(cx, |shell, cx| shell.set_view(view, window, cx)));
    }
    cx.run_until_parked();
}

#[gpui::test]
fn leaving_dual_undoes_a_swap_whose_right_pane_never_moved(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    let before = [0, 1].map(|side| back(&shell, cx, side));
    let session = saved(&shell, cx);
    cx.simulate_keystrokes(KEY);
    leaves_and_returns(&shell, cx);
    assert!(!swapping(&shell, cx));
    assert_eq!(asked(&shell, cx), ["/left", "/right"], "no late half");
    assert_eq!(saved(&shell, cx), session);
    lands(&shell, cx, 0, "/left");
    assert_eq!([0, 1].map(|side| back(&shell, cx, side)), before);
    assert_eq!(saved(&shell, cx), session);
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn leaving_dual_lets_the_right_pane_finish_or_undo_both(cx: &mut TestAppContext) {
    for opens in [false, true] {
        let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
        let session = saved(&shell, cx);
        cx.simulate_keystrokes(KEY);
        lands(&shell, cx, 0, "/right");
        leaves_and_returns(&shell, cx);
        assert_eq!(saved(&shell, cx), session, "both panes still draw /right");
        if opens {
            lands(&shell, cx, 1, "/left");
            assert_eq!(asked(&shell, cx), ["/right", "/left"]);
            assert!(saved(&shell, cx).contains(r#""paths":["/right","/left"]"#));
        } else {
            refuses(&shell, cx, 1);
            assert_eq!(asked(&shell, cx), ["/left", "/right"]);
            lands(&shell, cx, 0, "/left");
            lands(&shell, cx, 1, "/right");
            assert_eq!(saved(&shell, cx), session);
        }
        assert!(!swapping(&shell, cx));
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

// Nothing forbids one folder in both panes once the user asks for it.
#[gpui::test]
fn one_folder_opened_twice_on_purpose_is_saved(cx: &mut TestAppContext) {
    let (shell, cx) = dual(cx, "default", ["/left", "/right"], 0);
    cx.simulate_keystrokes(KEY);
    step(&shell, cx, 0, Step::Open("/next".into()));
    lands(&shell, cx, 0, "/next");
    step(&shell, cx, 0, Step::Open("/right".into()));
    lands(&shell, cx, 0, "/right");
    assert!(saved(&shell, cx).contains(r#""paths":["/right","/right"]"#));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
