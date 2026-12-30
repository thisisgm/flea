//! Menu placement, trigger alignment and card corners.
use super::{draw, drawn, focused, index_of, keys, plugin_from, saved, EXAMPLE, PRESET};
use crate::g2::plugin_settings::dropdown::ANCHOR_GAP;
use crate::list::Typeface;
use gpui::{point, px, size, TestAppContext, VisualTestContext};

const INSET_AT_14: f32 = 5.;

// The card's right edge on the trigger's right rail, its top just below the row, with strictly square corners at
// Sharp 0 and the compositor's radius otherwise.
#[gpui::test]
fn the_card_hangs_from_the_rail_with_the_compositor_corners(cx: &mut TestAppContext) {
    let (pane, _, mut cx) = focused(cx, saved("auto"), 1400.);
    let index = index_of(&pane, &mut cx, PRESET);
    let trigger = drawn(&pane, &mut cx, &format!("trigger:{index}")).expect("the pick is drawn");
    // A quad that wraps the pick closely: wider than it by its padding alone, so the row's own ground is not it.
    let washed = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let factor = window.scale_factor();
            let (inner, outer) = (trigger.scale(factor), trigger.dilate(px(20.)).scale(factor));
            window
                .painted_quads()
                .into_iter()
                .find(|q| {
                    q.bounds.left() < inner.left()
                        && q.bounds.left() > outer.left()
                        && q.bounds.right() > inner.right()
                        && q.bounds.right() < outer.right()
                })
                .map(|q| q.corner_radii.top_left)
        })
    };
    assert_eq!(washed(&mut cx), None, "the pick draws no ground at rest");
    keys(&mut cx, "enter");
    // The card fades in before its frame paints.
    cx.advance_clock(std::time::Duration::from_millis(400));
    draw(&mut cx);
    let row = drawn(&pane, &mut cx, &format!("row:{PRESET}")).expect("the row is drawn");
    for radius in [0., 8.] {
        cx.update(|_, cx| pane.update(cx, |pane, cx| pane.set_tokens(pane.tokens(), radius, cx)));
        draw(&mut cx);
        let frame = pane
            .read_with(&cx, |pane, _| pane.menu_frame())
            .expect("the card stays open");
        assert!(
            (frame.x + frame.w - f32::from(trigger.right())).abs() < 1.,
            "the card ends on the rail: {frame:?} against {trigger:?}"
        );
        assert!(
            (frame.y - f32::from(row.bottom()) - ANCHOR_GAP).abs() < 1.,
            "the card hangs from the row: {frame:?} under {row:?}"
        );
        let corner = cx.update(|window, _| {
            let factor = window.scale_factor();
            let bounds = gpui::Bounds::new(
                point(px(frame.x), px(frame.y)),
                gpui::size(px(frame.w), px(frame.h)),
            )
            .scale(factor);
            let quad = window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.bounds == bounds)
                .expect("the card paints its frame");
            (quad.corner_radii.top_left, px(radius).scale(factor))
        });
        assert_eq!(corner.0, corner.1, "the card's corners at radius {radius}");
        assert_eq!(
            washed(&mut cx),
            None,
            "the open pick draws no separate wash"
        );
        assert_eq!(
            drawn(&pane, &mut cx, &format!("trigger:{index}")),
            Some(trigger),
            "the trigger stays on the rail"
        );
    }
}

#[gpui::test]
fn the_card_uses_the_available_gap_below_the_row(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(Typeface::omarchy_default()));
    let (pane, _, mut cx) = focused(cx, saved("auto"), 1400.);
    let id = format!("row:{PRESET}");
    let row = drawn(&pane, &mut cx, &id).expect("the row is drawn");
    keys(&mut cx, "enter");
    let full = pane
        .read_with(&cx, |pane, _| pane.menu_frame())
        .expect("the card is open");
    keys(&mut cx, "escape");
    for spare in [0., 1., 2.] {
        let height = f32::from(row.bottom()) + full.h + INSET_AT_14 + spare;
        cx.simulate_resize(size(px(462.), px(height)));
        draw(&mut cx);
        let row = drawn(&pane, &mut cx, &id).expect("the row is drawn after resize");
        assert!(f32::from(row.top()) - full.h < INSET_AT_14);
        keys(&mut cx, "enter");
        let frame = pane
            .read_with(&cx, |pane, _| pane.menu_frame())
            .expect("the card is open at the lower boundary");
        assert_eq!(frame.h, full.h);
        assert!(frame.y >= f32::from(row.bottom()));
        assert_eq!(frame.y - f32::from(row.bottom()), spare);
        assert!(frame.y >= INSET_AT_14 && frame.y + frame.h <= height - INSET_AT_14);
        keys(&mut cx, "escape");
    }
}

// With no room under the row, the card uses the available gap above it.
#[gpui::test]
fn the_card_rises_above_a_row_near_the_window_bottom(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(Typeface::omarchy_default()));
    let fields: Vec<String> = (0..12)
        .map(|n| {
            format!(
                r#"{{"key": "f{n}", "label": "Field {n}", "type": "string", "defaultValue": ""}},"#
            )
        })
        .collect();
    let text = EXAMPLE.replacen(
        r#""schema": ["#,
        &format!(r#""schema": [{}"#, fields.concat()),
        1,
    );
    assert_ne!(text, EXAMPLE);
    let (pane, _, mut cx) = focused(cx, plugin_from(&text, None), 760.);
    keys(&mut cx, "enter");
    let row = drawn(&pane, &mut cx, &format!("row:{PRESET}")).expect("the row is drawn");
    let frame = pane
        .read_with(&cx, |pane, _| pane.menu_frame())
        .expect("the card is open");
    assert!(
        f32::from(row.bottom()) + frame.h > 760.,
        "the card does not fit under {row:?}"
    );
    assert!(
        (frame.y + frame.h + ANCHOR_GAP - f32::from(row.top())).abs() < 1.,
        "the card {frame:?} rises to the row {row:?}"
    );
    keys(&mut cx, "escape");
    let height = frame.h + INSET_AT_14 + f32::from(row.size.height) + 24.;
    cx.simulate_resize(size(px(462.), px(height)));
    draw(&mut cx);
    let id = format!("row:{PRESET}");
    for spare in [0., 1., 2.] {
        let top = frame.h + INSET_AT_14 + spare;
        let row = drawn(&pane, &mut cx, &id).expect("the row is drawn after resize");
        pane.update(&mut cx, |pane, cx| {
            pane.scroll += f32::from(row.top()) - top;
            cx.notify();
        });
        draw(&mut cx);
        let row = drawn(&pane, &mut cx, &id).expect("the scrolled row is drawn");
        assert_eq!(f32::from(row.top()), top);
        assert!(f32::from(row.bottom()) + frame.h > height - INSET_AT_14);
        keys(&mut cx, "enter");
        let fitted = pane
            .read_with(&cx, |pane, _| pane.menu_frame())
            .expect("the card is open at the upper boundary");
        assert_eq!(fitted.h, frame.h);
        assert!(fitted.y + fitted.h <= f32::from(row.top()));
        assert_eq!(f32::from(row.top()) - (fitted.y + fitted.h), spare);
        assert!(fitted.y >= INSET_AT_14 && fitted.y + fitted.h <= height - INSET_AT_14);
        keys(&mut cx, "escape");
    }
}
