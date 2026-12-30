//! A standing or pinned query wider than its room ends in an ellipsis before the way out, in either direction.
use super::{
    buttons::ButtonSizes,
    present::{Pin, StripText},
    strip::{StripElement, StripState, GAP, HEIGHT, PAD_X},
};
use crate::list::Typeface;
use gpui::{div, font, prelude::*, px, size, Context, IntoElement, Render, TestAppContext, Window};
use std::{borrow::Cow, cell::RefCell, rc::Rc};

struct Strip(Rc<RefCell<StripState>>, bool);

impl Render for Strip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        window.set_layout_mirrored(self.1);
        div()
            .size_full()
            .child(StripElement::for_pane(Rc::clone(&self.0)))
    }
}

fn words(query: &str, pinned: bool) -> StripText {
    StripText {
        query: query.to_owned().into(),
        caret: false,
        summary: "2 of 21 shown".into(),
        way_out: if pinned { "pinned" } else { "esc clears" }.into(),
        pin: Some(Pin {
            label: "Pin filter".into(),
            pinned,
            enabled: true,
            clear: "Clear filter".into(),
        }),
        ..Default::default()
    }
}

#[test]
fn a_long_standing_or_pinned_query_ends_in_an_ellipsis_before_the_way_out() {
    let platform = gpui_platform::current_platform(true).text_system();
    let mut app = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(platform)
        .build();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    let state = Rc::new(RefCell::new(StripState::new(Typeface::omarchy_default())));
    let strip = Strip(Rc::clone(&state), false);
    let (view, mut cx) = app.add_window_view(|_, _| strip);
    let latin = "quarterly report 2026 north region ".repeat(6);
    let arabic = "\u{62a}\u{642}\u{631}\u{64a}\u{631} \u{627}\u{644}\u{645}\u{628}\u{64a}\u{639}\u{627}\u{62a} 2026 ".repeat(8);
    for (query, mirrored) in [
        (&latin, false),
        (&latin, true),
        (&arabic, true),
        (&arabic, false),
    ] {
        for (width, base, pinned) in [320., 420., 560., 900.].into_iter().flat_map(|width| {
            [12, 14, 20]
                .into_iter()
                .flat_map(move |base| [(width, base, false), (width, base, true)])
        }) {
            let step = format!("{width} at {base}, pinned {pinned}, mirrored {mirrored}");
            {
                let mut strip = state.borrow_mut();
                strip.typeface = Typeface {
                    font: font("JetBrains Mono"),
                    ..Typeface::omarchy_default().at_base(base)
                };
                strip.text = words(query, pinned);
            }
            cx.simulate_resize(size(px(width), px(60.)));
            view.update(&mut cx, |strip, cx| {
                strip.1 = mirrored;
                cx.notify();
            });
            // The mirror a render sets holds from the next frame.
            for _ in 0..2 {
                cx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx);
                });
            }
            assert_eq!(cx.update(|window, _| window.layout_mirrored()), mirrored);
            let state = state.borrow();
            let laid = state.laid.expect("drawn");
            let scale = state.height() / HEIGHT;
            let drawn = state.query.words().expect("shaped").clone();
            let kept = drawn.strip_suffix('\u{2026}').expect("an ellipsis");
            assert!(!kept.is_empty() && query.starts_with(kept), "{step}");
            assert!(
                laid.query.right() + px(GAP * scale) <= laid.way_out.left() + px(0.01),
                "{step}: {laid:?}"
            );
            let clip = state.query.room().expect("the paint is bounded");
            assert!(clip.right() + px(GAP * scale) <= laid.way_out.left() + px(0.01));
            let unused = clip.right() - laid.query.right();
            assert!(unused < px(3. * base as f32), "{step}: {unused:?} unused");
            let pin = px(PAD_X * scale + 2. * ButtonSizes::at(scale).step);
            assert!(laid.way_out.right() <= laid.rule.right() - pin + px(0.01));
            assert_eq!(laid.summary, None, "{step}: no summary beside a cut query");
            // The ellipsis closes the reading end: the left of right-to-left words, the right of the others.
            let line = state.query.line.borrow();
            let run = line.run.as_ref().expect("shaped");
            let glyphs = run.line().runs.iter().flat_map(|run| &run.glyphs);
            let by_x = |a: &&gpui::ShapedGlyph, b: &&gpui::ShapedGlyph| {
                f32::from(a.position.x).total_cmp(&f32::from(b.position.x))
            };
            let last = if line.right_to_left {
                glyphs.min_by(by_x)
            } else {
                glyphs.max_by(by_x)
            };
            assert_eq!(last.map(|glyph| glyph.index), Some(kept.len()), "{step}");
        }
    }
}

#[gpui::test]
fn a_query_that_fits_stands_whole_and_a_resting_frame_cuts_nothing(cx: &mut TestAppContext) {
    let state = Rc::new(RefCell::new(StripState::new(Typeface::omarchy_default())));
    let strip = Strip(Rc::clone(&state), false);
    let (_, mut cx) = cx.add_window_view(|_, _| strip);
    cx.simulate_resize(size(px(560.), px(60.)));
    let frame = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
        });
    };
    state.borrow_mut().text = words("report", true);
    frame(&mut cx);
    assert_eq!(state.borrow().query.words().unwrap().as_ref(), "report");
    assert!(state.borrow().laid.unwrap().summary.is_some());
    state.borrow_mut().text = words(&"report ".repeat(40), true);
    frame(&mut cx);
    let shaped = state.borrow().shaped;
    frame(&mut cx);
    assert_eq!(state.borrow().shaped, shaped);
}
