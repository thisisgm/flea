//! The unlock card grows with the text size, as the other dialog cards do (#310).
use super::view_quad_tests::{card, close, paint};
use gpui::{px, Bounds, ScaledPixels, TestAppContext};

#[gpui::test]
fn a_long_drive_refusal_wraps_above_the_actions(cx: &mut TestAppContext) {
    let (view, mut cx, _) = card(cx, None);
    cx.simulate_resize(gpui::size(px(360.), px(560.)));
    cx.update(|window, cx| {
        window.set_rem_size(px(14.));
        view.update(cx, |view, cx| {
            let note = flea::ui_logic_device_rail::unlock::mount_note(
                "Archive backup from the previous production workstation",
            );
            view.host.card.as_mut().unwrap().note = Some((note, true));
            view.refresh(cx);
        });
    });
    paint(&mut cx);
    let note = cx.debug_bounds("g2-pl1-unlock-note").unwrap();
    assert!(note.size.height > px(16.) && note.size.height <= px(48.));
    view.read_with(&cx, |view, _| {
        let bounds = view.probes.card.get().unwrap();
        let unlock = view.probes.unlock.painted.get().unwrap();
        assert!(note.bottom() < unlock.top() && unlock.bottom() < bounds.bottom());
    });
}

#[gpui::test]
fn the_card_grows_with_the_text_size_like_the_other_dialog_cards(cx: &mut TestAppContext) {
    let (view, mut cx, _) = card(cx, None);
    let mut heights = Vec::new();
    for rem in [14., 21.] {
        cx.update(|window, _| window.set_rem_size(px(rem)));
        paint(&mut cx);
        heights.push(f32::from(view.read_with(&cx, |view, _| {
            view.probes.unlock.painted.get().unwrap().size.height
        })));
    }
    // The board's 30 px button at its 14 px body, and half again at a 21 px body (#310).
    assert!(
        close(heights[0], 30.),
        "button height at the board body: {}",
        heights[0]
    );
    assert!(
        close(heights[1], 45.),
        "button height at a 21 px body: {}",
        heights[1]
    );
}

/// The tallest framed bounds is the card; the hairline is the one pixel rule across it.
fn card_and_rule(quads: &[gpui::Quad], scale: f32) -> (Bounds<ScaledPixels>, Bounds<ScaledPixels>) {
    let card = quads
        .iter()
        .filter(|q| q.border_widths.top.0 > 0.)
        .map(|q| q.bounds)
        .max_by(|a, b| a.size.height.0.total_cmp(&b.size.height.0))
        .expect("the card paints its frame");
    let rule = quads
        .iter()
        .map(|q| q.bounds)
        .find(|b| {
            b.size.height.0 > 0.
                && b.size.height.0 <= scale
                && b.size.width.0 > card.size.width.0 / 2.
                && b.is_contained_within(&card)
        })
        .expect("the card paints its hairline");
    (card, rule)
}

// B167, board unlock.png: one card rhythm at the board's 1.2 line, 240 tall with the hairline 48 below the top.
#[gpui::test]
fn the_card_stands_240_tall_with_the_hairline_48_below_its_top(cx: &mut TestAppContext) {
    let (_view, mut cx, d) = card(cx, None);
    cx.update(|window, _| window.set_rem_size(px(14.)));
    let (card, rule) = card_and_rule(&paint(&mut cx), d.scale);
    let height = card.size.height.0 / d.scale;
    let hairline = (rule.origin.y.0 - card.origin.y.0) / d.scale;
    assert!((height - 240.).abs() < 0.5, "card height {height}");
    assert!(
        (hairline - 48.).abs() < 0.5,
        "hairline below the top {hairline}"
    );
}
