use super::*;

#[test]
fn u02_view_mode_follows_the_drawn_frame_while_selection_changes() {
    let mut cx = context();
    let (backend, _requests) = Backend::test_channel();
    let window = cx.open_window(size(px(1100.), px(700.)), |_, cx| shell_with(backend, cx));
    draw(&mut cx, window);
    let mut previous_mode = "list";
    // Columns is selected but still entering: this fixture has not answered its peeks.
    for (view, expected_mode) in [
        (View::Columns, "list"),
        (View::List, "list"),
        (View::Grid, "grid"),
        (View::Dual, "list"),
        (View::List, "list"),
    ] {
        window
            .update(&mut cx, |shell, window, cx| {
                if view == View::Dual {
                    shell.view = View::Dual;
                } else {
                    shell.set_view(view, window, cx);
                }
                assert_eq!(
                    call_now(shell, window, cx, "viewMode", &[]),
                    Reply::value(previous_mode),
                    "selecting {view:?} must not rewrite the previous frame's mode"
                );
            })
            .unwrap();
        draw(&mut cx, window);
        let applied = window.update(&mut cx, |shell, _, _| shell.view).unwrap();
        assert_eq!(applied, view, "the scene applied another view");
        if view == View::Columns {
            assert!(
                window
                    .update(&mut cx, |shell, _, _| {
                        shell.panes[0]
                            .as_ref()
                            .unwrap()
                            .columns
                            .as_ref()
                            .unwrap()
                            .entering
                    })
                    .unwrap(),
                "unanswered Columns entry must retain the List frame"
            );
        }
        assert_eq!(value(&mut cx, window, "viewMode"), expected_mode);
        previous_mode = expected_mode;
    }
    let second = window
        .update(&mut cx, |shell, _, _| {
            shell.panes[1].as_ref().map(|host| host.drawn_view)
        })
        .unwrap();
    assert_ne!(
        second,
        Some(Some(View::Dual)),
        "the hidden pane kept its dual record"
    );
}

// EY-441, Ipc.qml drawnCount is listArea.count: a standing filter answers the rows it narrowed to.
#[test]
fn drawn_count_answers_the_filter_rows_the_list_drew() {
    let mut cx = context();
    let (backend, _requests) = Backend::test_channel();
    let window = open(&mut cx, backend);
    draw(&mut cx, window);
    assert_eq!(value(&mut cx, window, "drawnCount"), "100000");
    window
        .update(&mut cx, |shell, _, _| {
            shell.panes[0].as_mut().unwrap().filter.shown = Some(Rc::from([1usize, 3]));
        })
        .unwrap();
    draw(&mut cx, window);
    assert_eq!(value(&mut cx, window, "drawnCount"), "2");
    window
        .update(&mut cx, |shell, _, _| {
            shell.panes[0].as_mut().unwrap().filter.shown = None;
        })
        .unwrap();
    draw(&mut cx, window);
    assert_eq!(value(&mut cx, window, "drawnCount"), "100000");
}
