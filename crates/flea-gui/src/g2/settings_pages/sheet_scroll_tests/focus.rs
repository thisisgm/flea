use super::{at, bounds, draw, near, notch, scrolled, searched, KEY_ROW, NOTCH_PX};
use crate::g2::settings_pages::seams::Ink;

#[test]
fn tab_and_backtab_reveal_the_cursor_after_wheeling() {
    for key in ["tab", "backtab"] {
        let mut open = searched("s");
        open.cx.update(|window, _| window.activate_window());
        draw(&mut open.cx);
        let point = at(&open);
        notch(&mut open.cx, point, 1.);
        assert!(near(scrolled(&open), NOTCH_PX) && NOTCH_PX > KEY_ROW);
        open.cx.simulate_keystrokes(key);
        draw(&mut open.cx);

        let body = bounds(&open, "body");
        let card = bounds(&open, "card");
        let top = bounds(&open, "content").top();
        assert!(top >= body.top() && top + gpui::px(KEY_ROW) <= body.bottom());
        open.cx.update(|window, cx| {
            let view = open.view.read(cx);
            assert_eq!(view.sheet.cursor, 0);
            assert!(view.results_focus.is_focused(window));
            let theme = cx
                .try_global::<crate::palette::Theme>()
                .copied()
                .unwrap_or_default();
            let ink = Ink::inherited(&window.text_style(), theme);
            let scale = window.scale_factor();
            let edges: Vec<_> = window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.background.as_solid() == Some(ink.controls.focus)
                        && quad.bounds.size.width == gpui::px(crate::controls::EDGE).scale(scale)
                        && card.scale(scale).contains(&quad.bounds.center())
                        && quad.content_mask.bounds.contains(&quad.bounds.center())
                })
                .collect();
            assert_eq!(edges.len(), 1, "{key} paints one strong edge");
            assert_eq!(edges[0].bounds.top(), top.scale(scale));
        });
    }
}
