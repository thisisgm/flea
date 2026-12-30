//! A wrapped swatch strip taller than the pane: keys keep the picked cell in view and never rock the scroll.
use super::choice_tests::{draw, drawn, index_of, opened_from, plugin_from, COLOR, EXAMPLE};
use super::page_tests::{go, listing};
use super::view::PluginsPane;
use flea::ui_logic_plugin_settings::pages::Row;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};

// The example with three more accents, sixteen in all, the most a choice may offer.
pub(super) fn sixteen_accents() -> String {
    let brown = r##"{"value": "brown", "label": "Brown", "swatch": "#986a44"}"##;
    let text = EXAMPLE.replace(
        brown,
        &format!(
            r##"{brown}, {{"value": "mint", "label": "Mint", "swatch": "#3eb489"}},
        {{"value": "sand", "label": "Sand", "swatch": "#c2b280"}},
        {{"value": "slate", "label": "Slate", "swatch": "#708090"}}"##
        ),
    );
    assert_ne!(text, EXAMPLE, "the accents were extended");
    text
}

fn scroll(pane: &Entity<PluginsPane>, cx: &mut VisualTestContext) -> f32 {
    pane.read_with(cx, |pane, _| pane.scroll)
}

#[gpui::test]
fn stepping_through_a_strip_taller_than_the_pane_keeps_the_picked_cell_in_view(
    cx: &mut TestAppContext,
) {
    let text = sixteen_accents();
    let (pane, wire, mut cx) = opened_from(cx, plugin_from(&text, None), 120., 160.);
    let index = index_of(&pane, &mut cx, COLOR);
    cx.update(|_, cx| pane.update(cx, |pane, _| go(&mut pane.page, &wire, COLOR)));
    draw(&mut cx);
    cx.simulate_keystrokes("left");
    draw(&mut cx);
    let frame = drawn(&pane, &mut cx, "pane").expect("the pane is drawn");
    let row = drawn(&pane, &mut cx, &format!("row:{COLOR}")).expect("the accent row is drawn");
    assert!(
        row.size.height > frame.size.height,
        "the accent strip {row:?} is taller than the pane {frame:?}"
    );
    let values = pane.read_with(&cx, |pane, _| match &pane.page().rows()[index] {
        Row::Choice { values, .. } => values.clone(),
        _ => panic!("the accent row is a choice"),
    });
    assert_eq!(values.len(), 16);
    let mut last = scroll(&pane, &mut cx);
    for (n, value) in values.iter().enumerate().skip(1) {
        cx.simulate_keystrokes("right");
        assert!(
            wire.last()
                .ends_with(&format!(r#""key":"color","value":"{value}"}}"#)),
            "{}",
            wire.last()
        );
        let reply = listing(
            wire.last_id(),
            vec![plugin_from(
                &text,
                Some(&format!(r#"{{"color":"{value}"}}"#)),
            )],
        );
        cx.update(|_, cx| pane.update(cx, |pane, cx| pane.receive(&reply, cx)));
        draw(&mut cx);
        let chip =
            drawn(&pane, &mut cx, &format!("chip:{index}:{n}")).expect("the picked chip is drawn");
        assert!(
            chip.top() >= frame.top() && chip.bottom() <= frame.bottom(),
            "chip {n} at {chip:?} is out of the pane {frame:?}"
        );
        let now = scroll(&pane, &mut cx);
        assert!(
            now >= last,
            "Right never scrolls back up: {now} after {last} at chip {n}"
        );
        last = now;
    }
    cx.simulate_keystrokes("right");
    draw(&mut cx);
    assert_eq!(
        scroll(&pane, &mut cx),
        last,
        "Right at the last option holds the view"
    );

    // A lower chip still in view picks with a click after the scroll.
    let lower = (0..15)
        .rev()
        .find(|n| {
            drawn(&pane, &mut cx, &format!("chip:{index}:{n}"))
                .is_some_and(|c| c.top() >= frame.top() && c.bottom() <= frame.bottom())
        })
        .expect("another chip shows beside the picked one");
    let chip = drawn(&pane, &mut cx, &format!("chip:{index}:{lower}")).expect("the chip is drawn");
    cx.simulate_click(chip.center(), Modifiers::none());
    assert!(
        wire.last()
            .ends_with(&format!(r#""value":"{}"}}"#, values[lower])),
        "{}",
        wire.last()
    );
}

// Entering the tall accent row with a key, its saved last pick shows at once. The chips record their boxes
// under the same gating a release build uses: no test-only probe feeds the reveal.
fn enter_with_a_late_pick(cx: &mut TestAppContext, from: &str, key: &str) {
    let text = sixteen_accents();
    let saved = plugin_from(&text, Some(r#"{"color":"slate"}"#));
    let (pane, wire, mut cx) = opened_from(cx, saved, 120., 160.);
    let index = index_of(&pane, &mut cx, COLOR);
    cx.update(|_, cx| pane.update(cx, |pane, _| go(&mut pane.page, &wire, from)));
    draw(&mut cx);
    assert_ne!(
        pane.read_with(&cx, |pane, _| pane.page().cursor()),
        Some(index)
    );
    cx.simulate_keystrokes(key);
    assert_eq!(
        pane.read_with(&cx, |pane, _| pane.page().cursor()),
        Some(index),
        "{key} lands on the accents"
    );
    draw(&mut cx);
    let frame = drawn(&pane, &mut cx, "pane").expect("the pane is drawn");
    let row = drawn(&pane, &mut cx, &format!("row:{COLOR}")).expect("the accent row is drawn");
    assert!(
        row.size.height > frame.size.height,
        "the accent row is taller than the pane"
    );
    let chip = drawn(&pane, &mut cx, &format!("chip:{index}:15")).expect("the saved pick is drawn");
    assert!(
        chip.top() >= frame.top() && chip.bottom() <= frame.bottom(),
        "{key}: the saved pick at {chip:?} shows in the pane {frame:?} on the first key"
    );
}

#[gpui::test]
fn down_into_a_tall_row_shows_its_saved_late_pick(cx: &mut TestAppContext) {
    enter_with_a_late_pick(cx, "example.file-icons:preset", "down");
}

#[gpui::test]
fn up_into_a_tall_row_shows_its_saved_late_pick(cx: &mut TestAppContext) {
    enter_with_a_late_pick(cx, "example.file-icons:variant", "up");
}
