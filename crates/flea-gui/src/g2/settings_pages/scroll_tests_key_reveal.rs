use super::*;

#[gpui::test]
fn keys_keep_the_drawn_cursor_row_inside_the_pane(cx: &mut TestAppContext) {
    let (view, _, mut cx) = hosted(cx, "menus");
    let focus = view.read_with(&cx, |view, _| view.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    draw(&mut cx);
    let steps = view.read_with(&cx, |view, _| view.panel.rows.len());
    for _ in 0..steps {
        cx.simulate_keystrokes("down");
        draw(&mut cx);
        let id = view.read_with(&cx, |view, _| view.panel.rows[view.panel.cursor].id.clone());
        let pane = rect(&view, &mut cx, "pane");
        let row = rect(&view, &mut cx, &format!("row:{id}"));
        assert!(
            row.top() >= pane.top() && row.bottom() <= pane.bottom() - px(PANE_FOOT),
            "{id} drawn inside the pane: {row:?} in {pane:?}"
        );
    }
    assert_eq!(
        scroll(&view, &mut cx),
        most(&view, &mut cx),
        "Down walks to the end"
    );
    for _ in 0..steps {
        cx.simulate_keystrokes("up");
    }
    draw(&mut cx);
    assert_eq!(scroll(&view, &mut cx), 0., "Up walks back to the top");
}

#[gpui::test]
fn keys_bring_the_highlighted_result_into_view(cx: &mut TestAppContext) {
    let (view, wheels, mut cx) = hosted(cx, "view");
    let focus = view.read_with(&cx, |view, _| view.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("/ s");
    draw(&mut cx);
    let lines = result_lines(&view, &mut cx);
    let hits = lines
        .iter()
        .filter_map(|(_, hit)| *hit)
        .max()
        .expect("results")
        + 1;
    let pane = rect(&view, &mut cx, "pane");
    let first = (0..lines.len())
        .find(|&at| lone(&lines, at))
        .expect("a first result");
    let first = format!("row:{}", lines[first].0);
    let top = rect(&view, &mut cx, &first).top();
    let mut below = 0;
    for _ in 1..hits {
        cx.simulate_keystrokes("down");
        draw(&mut cx);
        let hit = view.read_with(&cx, |view, _| view.panel.hit);
        let Some(at) = lines.iter().position(|(_, line)| *line == Some(hit)) else {
            continue;
        };
        if !lone(&lines, at) {
            continue;
        }
        let row = rect(&view, &mut cx, &format!("row:{}", lines[at].0));
        assert!(
            row.top() >= pane.top() && row.bottom() <= pane.bottom() - px(PANE_FOOT),
            "ST_SEARCH_KEYS: result {hit} drawn inside the pane: {row:?} in {pane:?}"
        );
        if rect(&view, &mut cx, &first).top() < top {
            below += 1;
        }
    }
    assert!(
        below > 0,
        "Down walks past the first screen of {hits} results"
    );
    // The wheel holds the results' ends, as it holds a section's.
    let at = inside(&view, &mut cx);
    for _ in 0..40 {
        notch(&mut cx, at, 1.);
    }
    let last = (0..lines.len())
        .rev()
        .find(|&at| lone(&lines, at))
        .expect("a last result");
    let last = format!("row:{}", lines[last].0);
    let held = rect(&view, &mut cx, &last);
    assert!(
        held.bottom() <= pane.bottom() - px(PANE_FOOT) + px(1.),
        "the wheel reaches the last result: {held:?} in {pane:?}"
    );
    notch(&mut cx, at, 1.);
    stroke(&mut cx, at, &[-40.]);
    assert_eq!(
        rect(&view, &mut cx, &last),
        held,
        "the wheel holds the last result"
    );
    for _ in 1..hits {
        cx.simulate_keystrokes("up");
    }
    draw(&mut cx);
    assert_eq!(
        rect(&view, &mut cx, &first).top(),
        top,
        "Up walks back to the first result"
    );
    assert_eq!(*wheels.borrow(), 0, "the window beneath sees no wheel");
}
