//! Pointer navigation when a menu's bottom trim changes without scrolling.
use super::super::super::lines::Env;
use super::super::super::tests::{window, with, WIDE};
use super::super::{Card, Face, Menu, Outcome};
use flea::ui_logic_context_menus::{fit, Entry, Text};
use gpui::{TestAppContext, Window};

fn card(menu: &Menu) -> &Card {
    menu.card.as_ref().expect("the main card is open")
}

fn expand_at_pointer(menu: &mut Menu, env: &Env, window: &Window) -> (f32, f32) {
    let entries = (0..12)
        .map(|index| Entry::leaf(index.to_string(), Text::Data(format!("Row {index}"))))
        .collect();
    let work = fit::Rect { h: 450., ..WIDE };
    menu.open(Face::File, entries, (40., 40.), work, "a", env, window);
    let before = card(menu);
    let (x, y) = (before.frame.x + 20., before.frame.y + 6. + 426.);
    assert_eq!((before.content_y, before.view_h), (0, 426));
    assert!(before.contains(x, y));
    assert_eq!(before.row_at(x, y), None);
    assert_eq!(menu.pointer_moved(x, y, env, window), Outcome::Nothing);

    for _ in 0..10 {
        menu.act("cursorDown", None, "a", env, window);
    }
    let after = card(menu);
    assert_eq!(after.cursor, Some(10));
    assert_eq!((after.content_y, after.view_h), (0, 430));
    assert_eq!(after.row_at(x, y), Some(11));
    (x, y)
}

#[gpui::test]
fn height_only_trim_expansion_preserves_cursor_on_pointer_jitter(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        let (x, y) = expand_at_pointer(menu, env, window);
        assert_eq!(card(menu).row_at(x + 1., y), Some(11));
        assert_eq!(menu.pointer_moved(x + 1., y, env, window), Outcome::Nothing);
        assert_eq!(card(menu).cursor, Some(10));
    });
}

#[gpui::test]
fn height_only_trim_contraction_allows_pointer_reentry(cx: &mut TestAppContext) {
    let (handle, _) = window(cx);
    with(cx, handle, |menu, env, window| {
        let (x, y) = expand_at_pointer(menu, env, window);
        let outside_x = card(menu).frame.x - 1.;
        assert_eq!(
            menu.pointer_moved(outside_x, y, env, window),
            Outcome::Nothing
        );
        assert_eq!(menu.pointer_moved(x, y, env, window), Outcome::Redraw);
        assert_eq!(card(menu).cursor, Some(11));

        for _ in 0..2 {
            menu.act("cursorUp", None, "a", env, window);
        }
        let trimmed = card(menu);
        assert_eq!(trimmed.cursor, Some(9));
        assert_eq!((trimmed.content_y, trimmed.view_h), (0, 426));
        assert!(trimmed.contains(x, y));
        assert_eq!(trimmed.row_at(x, y), None);
        assert_eq!(trimmed.row_at(x, y - 1.), Some(11));
        assert_eq!(menu.pointer_moved(x, y - 1., env, window), Outcome::Redraw);
        assert_eq!(card(menu).cursor, Some(11));
    });
}
