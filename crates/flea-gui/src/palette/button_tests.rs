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
