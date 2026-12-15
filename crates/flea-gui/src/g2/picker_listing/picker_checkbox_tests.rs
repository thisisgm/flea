//! The chooser grid's checkbox paints the lifted selection icon through the real listing surface.
use super::view::ListingView;
use super::view_tests::{english, listed, rows};
use crate::list::{Palette, Typeface};
use crate::palette::Theme;
use gpui::{px, size, TestAppContext};
use std::collections::HashSet;
use std::rc::Rc;

const NIGHT: &str = "background = \"#1a1b26\"\nforeground = \"#a9b1d6\"\naccent = \"#7aa2f7\"\n";

#[gpui::test]
fn picker_checkbox_paints_the_resolved_selection_icon_in_the_grid_surface(cx: &mut TestAppContext) {
    let theme = Theme::from_text(NIGHT);
    cx.update(|cx| cx.set_global(theme));
    let (view, cx) =
        cx.add_window_view(|_, _| ListingView::new(english(), Typeface::omarchy_default()));
    cx.simulate_resize(size(px(800.), px(600.)));
    view.update(cx, |view, cx| {
        view.open("/big");
        let generation = view.generation();
        assert!(view.receive(generation, &listed(2)));
        assert!(view.receive(generation, &rows(generation)));
        view.set_marks(Rc::new(HashSet::from(["/big/a.txt".to_owned()])), true);
        view.configure_picker(false);
        view.set_view("grid");
        cx.notify();
    });
    cx.run_until_parked();
    let (quads, scale, expected, raw, accent_frame) = cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let mut palette = Palette::inherited(&window.text_style(), theme);
        let raw = palette.selection.icon;
        palette.selection = palette.selection.for_window(palette.background, window, cx);
        let expected = crate::list::picker::checked_ink(&palette);
        assert_eq!(
            expected, palette.selection.icon,
            "checked_ink must resolve to the window-lifted selection icon"
        );
        (
            window.painted_quads(),
            window.scale_factor(),
            expected,
            raw,
            palette.accent_frame,
        )
    });
    assert_ne!(raw, expected, "the fixture needs a lifted selection icon");
    assert_ne!(
        accent_frame, expected,
        "the checked box must not fall back to the accent frame"
    );
    let mut frames = quads.iter().filter(|quad| {
        quad.border_style == gpui::BorderStyle::Solid
            && quad.border_widths.top.0 > 0.
            && (quad.border_widths.top.0 / scale - 2.0).abs() < 1e-3
            && quad.border_color.a > 0.
    });
    let frame = frames.next().expect("the checked box painted its frame");
    assert_eq!(frame.border_color, expected, "checked box ink");
    assert!(
        frames.all(|quad| quad.border_color == expected),
        "every checked box frame takes the selection icon"
    );
}
