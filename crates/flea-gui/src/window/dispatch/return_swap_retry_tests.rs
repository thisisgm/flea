//! A Back or Up asked again while the right pane waits for its turn in a swap still owes its row and its line.
use super::*;

fn owed() -> Entry {
    Entry {
        line: Some(LINES[1]),
        ..Entry::new(OWN[1], name(DEEP), DEEP)
    }
}

// The right pane enters its row, answered or not, and its return to the folder never answers.
fn returning(shell: &Entity<Shell>, cx: &mut VisualTestContext, answered: bool, back: Step) {
    step(shell, cx, 1, Step::Open(inside(OWN[1])));
    if answered {
        serve(shell, cx, 1, &inside(OWN[1]), &child());
    }
    step(shell, cx, 1, back);
    waits(shell, cx, OWN[1]);
}

// The step the right pane would leave behind now.
fn pending(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entry> {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[1].as_ref().unwrap();
        host.nav.pending_entry(&host.pane)
    })
}

// The row the one list request a Retry on the right sends asks for; its answer is withheld.
fn retries(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    sent();
    step(shell, cx, 1, Step::Retry);
    let mut lists = sent();
    lists.retain(|line| field_str(line, "c").as_deref() == Some("list"));
    assert_eq!(lists.len(), 1, "{lists:?}");
    assert_eq!(field_str(&lists[0], "path").as_deref(), Some(OWN[1]));
    field_str(&lists[0], "select")
}

// With its child unanswered the folder is also the last one listed, which a plain Retry would reload.
#[gpui::test]
fn a_back_retried_before_its_turn_keeps_its_row_and_line(cx: &mut TestAppContext) {
    for answered in [true, false] {
        let case = format!("child answered {answered}");
        let (shell, mut cx) = twice_visited(cx);
        returning(&shell, &mut cx, answered, Step::Back);
        assert_eq!(pending(&shell, &mut cx), Some(owed()), "{case}");
        swap(&shell, &mut cx);
        assert_eq!(retries(&shell, &mut cx), Some(inside(OWN[1])), "{case}");
        assert_eq!(pending(&shell, &mut cx), Some(owed()), "{case}");
        let (left, _) = left_right(&shell, &mut cx);
        assert_eq!(left, owed(), "{case}");
        step(&shell, &mut cx, 1, Step::Back);
        serve(&shell, &mut cx, 1, OWN[1], &folders(TOTAL));
        assert_eq!(stood(&shell, &mut cx, 1), (name(DEEP), LINES[1]), "{case}");
        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn an_undone_swap_gives_a_retried_back_its_row_and_line(cx: &mut TestAppContext) {
    for answered in [true, false] {
        let case = format!("child answered {answered}");
        let (shell, mut cx) = twice_visited(cx);
        returning(&shell, &mut cx, answered, Step::Back);
        let before = histories(&shell, &mut cx);
        swap(&shell, &mut cx);
        retries(&shell, &mut cx);
        serve(&shell, &mut cx, 0, OWN[1], &folders(TOTAL));
        assert_eq!(asked_on(&shell, &mut cx, 1), OWN[0], "{case}");
        sent();
        refuses(&shell, &mut cx, 1);
        assert_eq!(histories(&shell, &mut cx), before, "{case}");
        let select = answers_the_request(&shell, &mut cx, 1, OWN[1]);
        assert_eq!(select, Some(inside(OWN[1])), "{case}");
        serve(&shell, &mut cx, 1, OWN[1], &folders(TOTAL));
        assert_eq!(stood(&shell, &mut cx, 1), (name(DEEP), LINES[1]), "{case}");
        close(&shell, &mut cx);
    }
}

// The rows drawn before the Up stood on another row, which the retried listing must not return to.
#[gpui::test]
fn an_up_retried_before_its_turn_lands_on_its_child(cx: &mut TestAppContext) {
    let (shell, mut cx) = twice_visited(cx);
    stand(&shell, &mut cx, 1, 300, 90.);
    returning(&shell, &mut cx, false, Step::Up);
    swap(&shell, &mut cx);
    assert_eq!(retries(&shell, &mut cx), Some(inside(OWN[1])));
    serve(&shell, &mut cx, 1, OWN[1], &folders(TOTAL));
    assert_eq!(stood(&shell, &mut cx, 1).0, name(DEEP));
    let (left, _) = left_right(&shell, &mut cx);
    assert_eq!((left.name, left.index), (name(DEEP), DEEP));
    close(&shell, &mut cx);
}

// An Up from a folder that landed names its child and line whether its Retry is answered or refused with the swap.
#[gpui::test]
fn an_up_retried_before_its_turn_keeps_its_child_and_line(cx: &mut TestAppContext) {
    for refused in [false, true] {
        let case = format!("refused {refused}");
        let (shell, mut cx) = twice_visited(cx);
        returning(&shell, &mut cx, true, Step::Up);
        let up = pending(&shell, &mut cx);
        assert_eq!(up, Some(Entry { index: 0, ..owed() }), "{case}");
        let before = histories(&shell, &mut cx);
        swap(&shell, &mut cx);
        assert_eq!(retries(&shell, &mut cx), Some(inside(OWN[1])), "{case}");
        assert_eq!(pending(&shell, &mut cx), up, "{case}");
        if refused {
            serve(&shell, &mut cx, 0, OWN[1], &folders(TOTAL));
            refuses(&shell, &mut cx, 1);
            assert_eq!(histories(&shell, &mut cx), before, "{case}");
        } else {
            assert_eq!(Some(left_right(&shell, &mut cx).0), up, "{case}");
            step(&shell, &mut cx, 1, Step::Back);
        }
        serve(&shell, &mut cx, 1, OWN[1], &folders(TOTAL));
        assert_eq!(stood(&shell, &mut cx, 1), (name(DEEP), LINES[1]), "{case}");
        close(&shell, &mut cx);
    }
}

// The right pane takes its turn: the finished swap's Back, or the refused one's rollback, returns to the row and line.
fn returns_to_its_line(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    before: Option<&[History; 2]>,
    case: &str,
) {
    if let Some(before) = before {
        serve(shell, cx, 0, OWN[1], &folders(TOTAL));
        assert_eq!(asked_on(shell, cx, 1), OWN[0], "{case}");
        sent();
        refuses(shell, cx, 1);
        assert_eq!(&histories(shell, cx), before, "{case}");
        let select = answers_the_request(shell, cx, 1, OWN[1]);
        assert_eq!(select, Some(inside(OWN[1])), "{case}");
    } else {
        assert_eq!(left_right(shell, cx).0, owed(), "{case}");
        step(shell, cx, 1, Step::Back);
    }
    serve(shell, cx, 1, OWN[1], &folders(TOTAL));
    assert_eq!(stood(shell, cx, 1), (name(DEEP), LINES[1]), "{case}");
}

// A bookmark of the folder a Back or its Retry is out for asks for nothing new, so the return stays owed.
#[gpui::test]
fn the_same_place_opened_before_its_turn_keeps_the_row_a_back_owes(cx: &mut TestAppContext) {
    for (retried, refused) in [(false, false), (false, true), (true, false), (true, true)] {
        let case = format!("retried {retried}, refused {refused}");
        let (shell, mut cx) = twice_visited(cx);
        returning(&shell, &mut cx, true, Step::Back);
        let before = histories(&shell, &mut cx);
        swap(&shell, &mut cx);
        if retried {
            assert_eq!(retries(&shell, &mut cx), Some(inside(OWN[1])), "{case}");
        }
        sent();
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                let place = Step::OpenPlace(OWN[1].into());
                assert_eq!(shell.step(1, place, window, cx), Ok(false), "{case}");
            })
        });
        let lists = sent()
            .into_iter()
            .filter(|line| field_str(line, "c").as_deref() == Some("list"));
        assert_eq!(lists.count(), 0, "{case}");
        assert_eq!(pending(&shell, &mut cx), Some(owed()), "{case}");
        returns_to_its_line(&shell, &mut cx, refused.then_some(&before), &case);
        close(&shell, &mut cx);
    }
}

// The refusal ends the Back, so its Retry owes no row and the right pane leaves the one it had at the press.
#[gpui::test]
fn a_back_refused_then_retried_before_its_turn_keeps_its_row_and_line(cx: &mut TestAppContext) {
    for (answered, refused) in [(true, false), (true, true), (false, false), (false, true)] {
        let case = format!("child answered {answered}, refused {refused}");
        let (shell, mut cx) = twice_visited(cx);
        returning(&shell, &mut cx, answered, Step::Back);
        let before = histories(&shell, &mut cx);
        swap(&shell, &mut cx);
        refuses(&shell, &mut cx, 1);
        assert_eq!(retries(&shell, &mut cx), None, "{case}");
        let blank = Entry::new(OWN[1], "", 0);
        assert_eq!(pending(&shell, &mut cx), Some(blank), "{case}");
        returns_to_its_line(&shell, &mut cx, refused.then_some(&before), &case);
        close(&shell, &mut cx);
    }
}
