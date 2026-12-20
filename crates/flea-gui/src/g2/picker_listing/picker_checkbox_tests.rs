//! The chooser grid's checkbox paints the Settings checkbox through the real listing surface.
use super::view::ListingView;
use super::view_tests::{english, listed, rows};
use crate::list::{Palette, Typeface};
use crate::palette::Theme;
use gpui::{px, size, TestAppContext};
use std::collections::HashSet;
use std::rc::Rc;

const NIGHT: &str = "background = \"#1a1b26\"\nforeground = \"#a9b1d6\"\naccent = \"#7aa2f7\"\n";

#[gpui::test]
fn picker_checkbox_paints_the_settings_accent_in_the_grid_surface(cx: &mut TestAppContext) {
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
    let (quads, scale, expected) = cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let palette = Palette::inherited(&window.text_style(), theme);
        (
            window.painted_quads(),
            window.scale_factor(),
            palette.controls.focus,
        )
    });
    let checked = quads
        .iter()
        .find(|q| {
            q.background.as_solid() == Some(expected)
                && q.bounds.size.width == q.bounds.size.height
                && q.bounds.size.width.0 > 8. * scale
        })
        .expect("filled checkbox");
    assert!(!quads
        .iter()
        .any(|q| q.bounds == checked.bounds && q.border_widths.top.0 > 0.));
}
