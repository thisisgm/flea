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

struct DialogButtonProbe {
    primary: bool,
    destructive: bool,
    corner: f32,
    body: f32,
    focused: bool,
}

impl gpui::Render for DialogButtonProbe {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{div, prelude::*, px};

        let theme = Theme::default();
        let colors = Colors::for_theme(theme, theme.surface, theme.foreground);
        let state = ButtonState {
            primary: self.primary,
            destructive: self.destructive,
            focused: self.focused,
            ..Default::default()
        };
        let button = div()
            .id("test-dialog-button")
            .debug_selector(|| "test-dialog-button".into())
            .w(px(if self.body == 14. { 79. } else { 69. }))
            .h(px(crate::controls::button_height(self.body)))
            .flex()
            .items_center()
            .child(
                div()
                    .debug_selector(|| "test-dialog-label".into())
                    .child("Close"),
            );
        let paint = button_paint(colors, state);
        div().p(px(8.)).child(crate::controls::button_fill(
            button,
            self.corner,
            state,
            &paint,
        ))
    }
}

#[gpui::test]
fn dialog_buttons_keep_cancel_height_bounds_and_label_origin(cx: &mut gpui::TestAppContext) {
    for body in [12., 14.] {
        for corner in [0., 4., 8., 14.] {
            let mut capture = |primary, destructive, focused| {
                let (_, mut cx) = cx.add_window_view(|_, _| DialogButtonProbe {
                    primary,
                    destructive,
                    corner,
                    body,
                    focused,
                });
                let button = cx.debug_bounds("test-dialog-button").unwrap();
                let label = cx.debug_bounds("test-dialog-label").unwrap();
                let (scale, quads) = crate::presentation::frame_gate::capture(&mut cx);
                let theme = Theme::default();
                let colors = Colors::for_theme(theme, theme.surface, theme.foreground);
                let paint = button_paint(
                    colors,
                    ButtonState {
                        primary,
                        destructive,
                        focused,
                        ..Default::default()
                    },
                );
                crate::presentation::frame_gate::assert_button(
                    "dialog button",
                    &quads,
                    button.scale(scale),
                    scale,
                    corner,
                    &paint,
                );
                let left = f32::from(label.left() - button.left()) * scale;
                let right = f32::from(button.right() - label.right()) * scale;
                assert!(left > 0. && (left - right).abs() <= 0.01);
                (button, label)
            };
            let (cancel, _) = capture(false, false, false);
            assert_eq!(
                f32::from(cancel.size.height),
                if body == 14. { 30. } else { 26. }
            );
            for (primary, destructive) in [(false, false), (true, false), (false, true)] {
                let (rest, rest_label) = capture(primary, destructive, false);
                let (focus, focus_label) = capture(primary, destructive, true);
                assert_eq!(rest, cancel);
                assert_eq!(focus, cancel);
                assert_eq!(focus_label, rest_label);
            }
        }
    }
}

#[test]
fn mode_two_buttons_clear_stock_and_fallback_contrast_floors() {
    let stock = stock_fixture();
    let palettes = stock.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(palettes.len(), 23);
    let mut minimum = f64::INFINITY;
    for (name, theme) in palettes
        .iter()
        .map(|(name, spec)| (name.as_str(), Theme::from_text(spec.as_str().unwrap())))
        .chain([
            (
                "fallback dark",
                Theme::from_text("background='#1a1b26'\nforeground='#c0caf5'\naccent='#7aa2f7'"),
            ),
            (
                "fallback light",
                Theme::from_text("background='#eff1f5'\nforeground='#4c4f69'\naccent='#1e66f5'"),
            ),
            (
                "high contrast",
                Theme {
                    high_contrast: true,
                    ..Theme::default()
                },
            ),
        ])
    {
        for base in [theme.surface, theme.background] {
            let colors = Colors::for_theme(theme, base, theme.foreground);
            for destructive in [false, true] {
                let state = ButtonState {
                    primary: !destructive,
                    destructive,
                    ..Default::default()
                };
                let solid = if destructive {
                    colors.urgent
                } else {
                    colors.focus
                };
                let rest = button_paint(colors, state);
                let focused = button_paint(
                    colors,
                    ButtonState {
                        focused: true,
                        ..state
                    },
                );
                assert_eq!(rest.frame(8.), None);
                assert_eq!(focused.frame(8.), None);
                assert_eq!(focused.ground, solid);
                let step = ratio(color(rest.ground).quantized(), color(solid).quantized());
                let floor = if destructive { 3.10 } else { 3. };
                assert!(
                    step >= floor,
                    "{name} destructive={destructive}: fill step {step}"
                );
                minimum = minimum.min(step);
                for focused in [false, true] {
                    let fills =
                        [(false, false), (true, false), (true, true)].map(|(hovered, pressed)| {
                            let paint = button_paint(
                                colors,
                                ButtonState {
                                    focused,
                                    hovered,
                                    pressed,
                                    ..state
                                },
                            );
                            let fill = color(paint.ground).quantized();
                            let plate = ratio(color(paint.label).quantized(), fill);
                            let floor = if destructive && !focused { 5.5 } else { 4.61 };
                            assert!(
                                plate >= floor,
                                "{name} destructive={destructive} focused={focused}: label {plate}"
                            );
                            assert_eq!(paint.frame(8.), None);
                            fill
                        });
                    assert!(
                        fills.windows(2).all(|pair| pair[0] != pair[1]),
                        "{name} destructive={destructive} focused={focused}: fills {fills:?}"
                    );
                }
            }
            let secondary = button_paint(
                colors,
                ButtonState {
                    focused: true,
                    ..Default::default()
                },
            );
            let rest = button_paint(colors, ButtonState::default());
            assert_eq!(rest.frame(8.), Some((colors.bezel, 1., 5., 0.)));
            assert_eq!(secondary.frame(8.), None);
            let rest_ground = color(rest.ground).quantized();
            let focus_ground = color(secondary.ground).quantized();
            assert!(
                ratio(rest_ground, focus_ground) >= 1.45,
                "{name}: tonal step"
            );
            assert!(ratio(color(secondary.label).quantized(), focus_ground) >= 7.05);
            assert!(ratio(color(rest.label).quantized(), rest_ground) >= 7.05);
            let light = color(base).quantized().luminance() > 0.179;
            assert_eq!(
                focus_ground.luminance() < rest_ground.luminance(),
                light,
                "{name}: polarity"
            );
        }
    }
    println!("Minimum filled button focus fill contrast: {minimum:.3}:1");
}
