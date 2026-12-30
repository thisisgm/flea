//! Assistive edits reach the live field, and its cached drawing follows them.
use super::{
    clipboard_tests::{focus, open},
    dialog::Focus,
    drawing::Rect,
    view::NetworkView,
};
use crate::accessibility::text::tests::{assert_replaced, bound, editor_id, select};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::ops::Range;

fn settle(visual: &mut VisualTestContext) {
    for _ in 0..2 {
        visual.update(|window, cx| window.draw(cx));
    }
}

/// The Host field's selected bytes, its selection or caret box, and its text's scroll.
fn painted(
    visual: &mut VisualTestContext,
    card: &Entity<NetworkView>,
) -> (Range<usize>, Vec<Rect>, f32) {
    settle(visual);
    card.read_with(visual, |view, _| {
        let drawn = view.drawn.borrow();
        let own = Some(Focus::Host);
        let boxes = drawn.boxes.iter().filter(|item| item.field == own);
        let text = drawn.text.iter().find(|text| text.field == own).unwrap();
        let clip = text.clip.unwrap();
        (
            view.input.selected.clone(),
            boxes.map(|item| item.rect).collect(),
            clip.x + 9. * view.scale - text.rect.x,
        )
    })
}

/// Each assistive selection must draw exactly as the same keyboard selection does.
fn check(cx: &mut TestAppContext, value: &str, cases: &[(usize, usize, &str)]) {
    let (card, _, mut visual) = open(cx);
    visual.simulate_accessibility_activation();
    focus(&mut visual, &card, Focus::Host);
    visual.simulate_input(value);
    let mut before = painted(&mut visual, &card);
    for &(anchor, target, keys) in cases {
        select(&mut visual, anchor, target);
        let assistive = painted(&mut visual, &card);
        assert_ne!(assistive.1, before.1, "{keys}: the old drawing stayed");
        assert_eq!(assistive.1.len(), 1, "one caret or selection");
        assert_eq!(assistive.1[0].w > 1., anchor != target, "{keys}");
        visual.simulate_keystrokes("end");
        visual.simulate_keystrokes(keys);
        assert_eq!(assistive, painted(&mut visual, &card), "{keys}");
        before = assistive;
    }
}

#[gpui::test]
fn an_assistive_selection_and_collapse_redraw_the_host(cx: &mut TestAppContext) {
    check(
        cx,
        "server",
        &[
            (0, 3, "home shift-right shift-right shift-right"),
            (0, 0, "home"),
            (6, 0, "shift-home"),
            (6, 6, "end"),
        ],
    );
}

#[gpui::test]
fn an_assistive_selection_scrolls_a_long_host(cx: &mut TestAppContext) {
    let value = "server-".repeat(60);
    let end = value.len();
    check(
        cx,
        &value,
        &[
            (0, 3, "home shift-right shift-right shift-right"),
            (end, end, "end"),
            (end, 0, "shift-home"),
            (end, end, "end"),
            (0, 0, "home"),
        ],
    );
}

#[gpui::test]
fn a_queued_edit_never_reaches_a_later_network_field(cx: &mut TestAppContext) {
    let (card, _, mut visual) = open(cx);
    visual.simulate_accessibility_activation();
    focus(&mut visual, &card, Focus::Host);
    visual.simulate_input("server");
    let stale = editor_id(&mut visual);
    focus(&mut visual, &card, Focus::Path);
    visual.simulate_input("share");
    assert_replaced(&mut visual, stale, "share");
    // Back on the first field, whose earlier session has ended.
    focus(&mut visual, &card, Focus::Host);
    assert_replaced(&mut visual, stale, "server");
}

#[gpui::test]
fn the_host_binds_only_for_an_assistive_client(cx: &mut TestAppContext) {
    let before = bound();
    let (card, _, mut visual) = open(cx);
    focus(&mut visual, &card, Focus::Host);
    visual.simulate_input("server");
    settle(&mut visual);
    assert_eq!(bound(), before, "nobody is reading the tree");
    visual.simulate_accessibility_activation();
    focus(&mut visual, &card, Focus::Host);
    assert!(bound() > before);
}
