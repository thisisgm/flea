//! A live text size change must move the input method and the painted query together.
use super::{edit, frame, input, key, open};
use crate::{
    g2::{file_search::strip as search, listing_filter::strip::StripState},
    list::Typeface,
};
use gpui::{px, size, TestAppContext};

#[gpui::test]
fn filter_follows_search_through_live_resize_and_escape(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    let mut handler = input(cx, handle);
    for (base, height) in [(10, 24.), (14, 30.), (20, 43.), (14, 30.)] {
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
        assert_eq!(shell.slots.strip_heights, [0.; 2]);
    });
}

// Only the buttons need the pointer floor, so the chooser's strip keeps the header's height at every text size.
#[test]
fn a_strip_without_buttons_keeps_the_header_height() {
    for (base, height) in [(9, 19.), (10, 21.), (11, 24.), (12, 26.), (14, 30.)] {
        let face = Typeface::omarchy_default().at_base(base);
        assert_eq!(StripState::new(face).height(), height, "at {base}");
    }
}

// A typed line wider than its field marks each side it scrolls past, never over its caret, and stands cut once the list has the keys.
#[gpui::test]
fn a_long_typed_line_marks_the_sides_it_scrolls_past(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    let mut handler = input(cx, handle);
    let long = "w".repeat(400);
    handler.replace_text_in_range(None, &long);
    let steps = [(400, [true, false]), (0, [false, true])]
        .into_iter()
        .chain((100..300).rev().map(|at| (at, [true, true])))
        .chain((100..300).map(|at| (at, [true, true])));
    for (at, sides) in steps {
        edit(cx, handle, |shell, _, _| {
            let owner = &shell.panes[0].as_ref().unwrap().filter.owner;
            owner.entry.borrow_mut().move_to(at);
        });
        frame(cx, handle);
        edit(cx, handle, |shell, _, _| {
            let strip = shell.panes[0].as_ref().unwrap().filter.strip.borrow();
            let (caret, room) = (
                strip.laid.unwrap().caret.unwrap(),
                strip.query.room().unwrap(),
            );
            let cuts = strip.query.cuts();
            assert_eq!(cuts.map(|cut| cut.is_some()), sides, "caret at {at}");
            let (start, end) = (
                cuts[0].unwrap_or(room.left()),
                cuts[1].unwrap_or(room.right()),
            );
            assert!(
                start <= caret.left() && caret.right() <= end + px(0.5),
                "caret at {at}: {caret:?} is outside {start:?}..{end:?}"
            );
        });
    }
    edit(cx, handle, |shell, _, cx| shell.commit_filter_typing(0, cx));
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let filter = &shell.panes[0].as_ref().unwrap().filter;
        assert!(!filter.owner.typing() && filter.owner.query() == long);
        let strip = filter.strip.borrow();
        assert!(strip.query.words().unwrap().ends_with('\u{2026}'));
        assert_eq!(strip.query.cuts(), [None; 2]);
    });
}
