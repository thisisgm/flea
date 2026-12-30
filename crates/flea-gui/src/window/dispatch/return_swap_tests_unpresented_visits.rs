use super::*;

#[gpui::test]
fn a_right_pane_that_starts_waiting_before_its_turn_leaves_its_last_visit(cx: &mut TestAppContext) {
    let (shell, mut cx) = twice_visited(cx);
    step(&shell, &mut cx, 1, Step::Open(inside(OWN[1])));
    serve(&shell, &mut cx, 1, &inside(OWN[1]), &child());
    step(&shell, &mut cx, 1, Step::Open(OWN[1].into()));
    swap(&shell, &mut cx);
    waits(&shell, &mut cx, OWN[1]);
    let (left, visits) = left_right(&shell, &mut cx);
    assert_eq!(left, Entry::new(OWN[1], "", 0));
    let last = visits.last().unwrap();
    assert_eq!((last.line, last.stale), (Some(LINES[1]), false));
    up_returns_to_its_line(&shell, &mut cx, "before its turn");
    close(&shell, &mut cx);
}

// A reload never leaves the folder, so once its wait clears the rows the visit it began from is still the one left.
#[gpui::test]
fn a_slow_reload_leaves_the_visit_it_began_from(cx: &mut TestAppContext) {
    for (pressed_first, retried) in [(false, false), (false, true), (true, false)] {
        let case = format!("pressed first {pressed_first}, retried {retried}");
        let (shell, mut cx) = twice_visited(cx);
        step(&shell, &mut cx, 1, Step::Reload);
        if pressed_first {
            swap(&shell, &mut cx);
        }
        waits(&shell, &mut cx, OWN[1]);
        if retried {
            step(&shell, &mut cx, 1, Step::Retry);
            waits(&shell, &mut cx, OWN[1]);
        }
        if !pressed_first {
            swap(&shell, &mut cx);
        }
        let (left, visits) = left_right(&shell, &mut cx);
        let reloaded = Entry {
            line: Some(LINES[1]),
            ..Entry::new(OWN[1], name(DEEP), DEEP)
        };
        assert_eq!(left, reloaded, "{case}");
        assert!(visits.iter().all(|entry| entry.stale), "{case}: {visits:?}");
        up_returns_to_its_line(&shell, &mut cx, &case);
        for path in [inside(OWN[1]), OWN[0].into(), OWN[1].into()] {
            step(&shell, &mut cx, 1, Step::Back);
            assert_eq!(asked_on(&shell, &mut cx, 1), path);
            serve(&shell, &mut cx, 1, &path, &folders(TOTAL));
        }
        assert_eq!(
            stood(&shell, &mut cx, 1),
            (name(DEEP), LINES[1]),
            "Back, {case}"
        );
        close(&shell, &mut cx);
    }
}
