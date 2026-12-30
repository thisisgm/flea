//! A sort's highlights leave with the rows they mark, never before; a refused sort leaves both where they were.
use super::*;

fn select(shell: &Entity<Shell>, cx: &mut VisualTestContext, rows: &[usize]) {
    shell.update(cx, |shell, cx| {
        let host = shell.panes[0].as_mut().unwrap();
        *host.selected = rows.to_vec();
        host.input.selection.changed(&host.selected);
        cx.notify();
    });
}

fn selected(shell: &Entity<Shell>, cx: &VisualTestContext) -> Vec<usize> {
    shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().selected.to_vec()
    })
}

#[gpui::test]
fn a_sort_keeps_its_highlights_until_the_sorted_rows_replace_them(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_lines();
    let (shell, mut cx) = mount(backend, cx, true);
    select(&shell, &mut cx, &[1]);
    let before = frame(&shell, &mut cx);
    cx.simulate_keystrokes("s");
    for _ in 0..14 {
        assert_eq!(selected(&shell, &cx), [1], "a held row lost its highlight");
        assert_eq!(frame(&shell, &mut cx), before);
        cx.advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
    }
    land(&shell, &mut cx, "/work", 4, &["Empty", "A"]);
    assert!(
        selected(&shell, &cx).is_empty(),
        "positions never cross into the sorted rows"
    );
    assert_eq!(frame(&shell, &mut cx), ["Empty", "A"]);
    // Every row marked means the same rows in any order, so a select-all alone crosses the sort.
    select(&shell, &mut cx, &[0, 1]);
    cx.simulate_keystrokes("s");
    assert_eq!(selected(&shell, &cx), [0, 1]);
    land(&shell, &mut cx, "/work", 5, &["A", "Empty"]);
    assert_eq!(selected(&shell, &cx), [0, 1]);
}

#[gpui::test]
fn a_refused_sort_leaves_the_selection_with_the_rows_it_kept(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_lines();
    let (shell, mut cx) = mount(backend, cx, true);
    select(&shell, &mut cx, &[1]);
    let before = frame(&shell, &mut cx);
    cx.simulate_keystrokes("s");
    frame(&shell, &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                Event::Refused {
                    operation: "sort".into(),
                    path: "/work".into(),
                    message: "permission denied".into(),
                    mode: 0,
                },
                window,
                cx,
            )
        })
    });
    cx.run_until_parked();
    assert_eq!(selected(&shell, &cx), [1]);
    assert_eq!(frame(&shell, &mut cx), before);
    shell.read_with(&cx, |shell, _| {
        assert!(!shell.panes[0].as_ref().unwrap().pane.busy());
    });
}
