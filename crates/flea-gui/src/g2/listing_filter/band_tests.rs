//! A live text size change must move the input method and the painted query together.
use super::{edit, frame, input, key, open};
use crate::g2::file_search::strip as search;
use gpui::{px, size, TestAppContext};

#[gpui::test]
fn filter_follows_search_through_live_resize_and_escape(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    let mut handler = input(cx, handle);
    for (base, height) in [(10, 21.), (14, 30.), (20, 43.), (14, 30.)] {
        edit(cx, handle, |shell, _, cx| {
            shell.launch.settings.data = flea::jsondoc::parse(&format!(
                "{{\"display\":{{\"textSize\":{{\"mode\":{base}}}}}}}"
            ))
            .unwrap();
            cx.notify();
        });
        frame(cx, handle);
        let candidate = handler.bounds_for_range(0..0).expect("active input");
        let before = edit(cx, handle, |shell, window, _| {
            assert!(shell.focus.is_focused(window));
            assert_eq!(shell.slots.strip_height_for(0), height);
            assert_eq!(shell.slots.strip_height_for(1), 0.);
            let strip = shell.panes[0].as_ref().unwrap().filter.strip.borrow();
            let laid = strip.laid.unwrap();
            let caret = laid.caret.unwrap();
            let scale = height / search::HEIGHT;
            assert_eq!(laid.rule.bottom() - laid.query.top(), px(height));
            assert_eq!(laid.mark.size.width, px(search::MARK * scale));
            assert_eq!(
                caret.size,
                size(px(search::CARET_W * scale), px(search::CARET_H * scale))
            );
            assert_eq!(candidate.top(), caret.top());
            assert_eq!(candidate.bottom(), caret.bottom());
            let middle = laid.query.top() + laid.query.size.height / 2.;
            for item in [laid.mark, caret, laid.way_out] {
                assert!((item.top() + item.size.height / 2. - middle).abs() < px(0.01));
            }
            let room = strip.query.room().unwrap();
            assert_eq!(room.top(), laid.query.top());
            assert_eq!(laid.query.bottom(), laid.rule.top());
            assert_eq!(room.bottom(), laid.rule.top());
            assert!(
                (room.right() + px(search::GAP * scale) - laid.way_out.left()).abs() < px(0.01)
            );
            (laid, strip.shaped)
        });
        frame(cx, handle);
        edit(cx, handle, |shell, _, _| {
            let strip = shell.panes[0].as_ref().unwrap().filter.strip.borrow();
            assert_eq!((strip.laid.unwrap(), strip.shaped), before);
        });
    }
    key(cx, handle, "escape", false);
    frame(cx, handle);
    edit(cx, handle, |shell, window, _| {
        assert!(shell.focus.is_focused(window));
        assert!(shell.slots.strips[0].is_none());
        assert_eq!(shell.slots.strip_height, 0.);
    });
}
