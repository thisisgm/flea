//! Compare mounted positions across the editor's modes, including the list-only fallback.
use super::{draw, Fixture};
use crate::controls::EDGE;
use crate::presentation::frame_gate::capture;
use gpui::{px, size, Bounds, Pixels};

impl Fixture {
    fn bounds(&mut self, selector: &'static str) -> Bounds<Pixels> {
        self.open
            .cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"))
    }

    pub(super) fn assert_row_edge(&mut self, selector: &'static str, visible: bool) {
        let (scale, quads) = capture(&mut self.open.cx);
        let row = self.bounds(selector).scale(scale);
        let widths: Vec<_> = quads
            .iter()
            .filter(|quad| {
                quad.bounds.origin == row.origin
                    && quad.bounds.size.height == row.size.height
                    && quad.bounds.size.width <= px(3.).scale(scale)
            })
            .map(|quad| quad.bounds.size.width)
            .collect();
        if visible {
            assert_eq!(widths, [px(EDGE).scale(scale)]);
        } else {
            assert!(widths.is_empty(), "{selector}: found a competing edge");
        }
    }

    fn chord(&mut self, index: usize) -> Bounds<Pixels> {
        let keys = self.open.view.read_with(&self.open.cx, |view, _| {
            view.sheet.result_keys(index).to_owned()
        });
        self.bounds(Box::leak(format!("sheet-keys-{keys}").into_boxed_str()))
    }
}

#[test]
fn keyboard_and_list_share_the_search_edges() {
    for (w, h, margin) in [(1280., 800., 24.), (720., 540., 8.)] {
        let mut f = Fixture::new();
        f.open.cx.update(|window, _| window.activate_window());
        f.open.cx.simulate_resize(size(px(w), px(h)));
        draw(&mut f.open.cx);
        let card = f.bounds("sheet-card");
        let search = f.bounds("sheet-search");
        let row = f.bounds("sheet-action-cursorDown");
        let text = f.bounds("sheet-wording-0");
        let change = f.bounds("sheet-set-cursorDown");
        let chord = f.chord(0);
        assert_eq!(card.top(), px(margin));
        assert_eq!(card.bottom(), px(h - margin));
        assert_eq!(row.size.height, px(28.));
        assert_eq!(row.left(), card.left() + px(9.));
        assert_eq!(text.left(), search.left());
        assert_eq!(text.right() + px(14.), chord.left());
        assert_eq!(change.right(), search.right());
        assert_eq!(chord.right(), f.chord(1).right());
        assert_eq!(f.bounds("sheet-heading-0").size.height, px(24.));
        if w == 1280. {
            let tray = f.bounds("sheet-tray");
            let board = f.bounds("sheet-keyboard");
            assert_eq!((tray.left(), tray.right()), (search.left(), search.right()));
            assert_eq!(board.left() - tray.left(), px(8.));
            assert_eq!(tray.right() - board.right(), px(8.));
            assert_eq!(board.top() - tray.top(), px(8.));
            assert_eq!(tray.bottom() - board.bottom(), px(8.));
        } else {
            assert!(f.open.cx.debug_bounds("sheet-tray").is_none());
        }
        f.press("ctrl-f c o p y");
        f.assert_row_edge("sheet-action-copy", false);
        f.press("tab");
        f.assert_row_edge("sheet-action-copy", true);
        f.open.cx.deactivate_window();
        f.assert_row_edge("sheet-action-copy", false);
        f.open.cx.update(|window, _| window.activate_window());
        f.assert_row_edge("sheet-action-copy", true);
        assert_eq!(f.chord(0), chord);
        f.press("enter");
        assert_eq!(f.chord(0), chord);
        f.press("ctrl-d");
        assert_eq!(f.chord(0), chord);
        let banner = f.bounds("sheet-recording");
        assert_eq!(
            (banner.left(), banner.right()),
            (search.left(), search.right())
        );
        assert_eq!(banner.center().y, f.bounds("sheet-cancel").center().y);
        assert_eq!(banner.right() - f.bounds("sheet-cancel").right(), px(13.));
    }
}

#[test]
fn reset_does_not_move_shortcuts_or_the_list() {
    let mut f = Fixture::new();
    let chord = f.chord(0);
    let search = f.bounds("sheet-search");
    f.click("sheet-set-cursorDown");
    f.press("f6");
    assert_eq!(f.chord(0).right(), chord.right());
    assert_eq!(f.chord(1).right(), chord.right());
    assert_eq!(
        f.bounds("sheet-reset-cursorDown").left(),
        chord.right() + px(14.)
    );
    assert_eq!(f.bounds("sheet-reset-all").right(), search.right());
    f.click("sheet-reset-all");
    assert_eq!(f.chord(0).right(), chord.right());
    assert_eq!(f.chord(0).top(), chord.top());
}
