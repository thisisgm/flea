use super::*;
#[test]
fn mid_grey_primary_states_keep_distinct_fills_and_readable_labels() {
    for (bg, ink) in [("808080", "000000"), ("7f7f7f", "ffffff")] {
        let theme = Theme::from_text(&format!(
            "background='#{bg}'\nforeground='#{ink}'\naccent='#{ink}'"
        ));
        let colors = Colors::for_theme(theme, theme.background, theme.foreground);
        let mut state = ButtonState {
            primary: true,
            ..Default::default()
        };
        let steps = [(false, false), (true, false), (true, true)];
        let [rest, hover, press] = steps.map(|(hovered, pressed)| {
            (state.hovered, state.pressed) = (hovered, pressed);
            let paint = button_paint(colors, state);
            let fill = color(paint.ground).quantized();
            assert!(ratio(color(paint.label).quantized(), fill) >= 4.5);
            ratio(fill, color(theme.surface).quantized())
        });
        assert!(
            rest != hover && hover != press && rest != press,
            "{bg}/{ink}: {rest}, {hover}, {press}"
        );
    }
}

#[test]
fn unchanged_catppuccin_cards_keep_both_control_palettes_hot() {
    let stock = stock_fixture();
    let spec = stock.get("palettes").unwrap().get("catppuccin").unwrap();
    let theme = Theme::from_text(spec.as_str().unwrap());
    let style = gpui::TextStyle::default();
    CACHE.with_borrow_mut(|cache| *cache = [None; 4]);
    RESOLVES.set(0);
    let warm = CardPalette::from_theme(&style, theme, 0.);
    assert_eq!(RESOLVES.get(), 2);
    for _ in 1..10 {
        assert_eq!(CardPalette::from_theme(&style, theme, 0.), warm);
    }
    assert_eq!(RESOLVES.get(), 2);
}

struct FocusedDialogButton {
    destructive: bool,
}

impl gpui::Render for FocusedDialogButton {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{div, prelude::*, px};

        let theme = Theme::default();
        let colors = Colors::for_theme(theme, theme.surface, theme.foreground);
        let state = ButtonState {
            primary: !self.destructive,
            destructive: self.destructive,
            focused: true,
            ..Default::default()
        };
        let button = div()
            .id("test-dialog-button")
            .debug_selector(|| "test-dialog-button".into())
            .w(px(100.))
            .h(px(30.))
            .flex()
            .items_center()
            .child(
                div()
                    .debug_selector(|| "test-dialog-label".into())
                    .child("Close"),
            );
        crate::controls::dialog_button(button, colors, 5., state)
    }
}

#[gpui::test]
fn focused_filled_buttons_center_the_label_inside_the_focus_outline(cx: &mut gpui::TestAppContext) {
    for destructive in [false, true] {
        let (_, cx) = cx.add_window_view(|_, _| FocusedDialogButton { destructive });
        let (quads, scale) = cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            (window.painted_quads(), window.scale_factor())
        });
        let button = cx.debug_bounds("test-dialog-button").unwrap();
        let label = cx.debug_bounds("test-dialog-label").unwrap();
        let ring = quads
            .iter()
            .find(|quad| {
                quad.bounds.left().0 == f32::from(button.left()) * scale
                    && quad.bounds.size.width.0 == f32::from(button.size.width) * scale
                    && quad.border_widths.left.0 > 0.
            })
            .expect("the filled button has a focus outline");
        let left = f32::from(label.left() - button.left()) * scale - ring.border_widths.left.0;
        let right = f32::from(button.right() - label.right()) * scale - ring.border_widths.right.0;
        assert!(
            left > 0. && (left - right).abs() <= 0.01,
            "{left} vs {right}"
        );
        assert_eq!(ring.border_widths.left, ring.border_widths.right);
        assert_eq!(ring.border_widths.top, ring.border_widths.left);
        assert_eq!(ring.border_widths.bottom, ring.border_widths.left);
    }
}
