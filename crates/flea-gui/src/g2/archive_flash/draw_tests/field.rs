use super::*;
use crate::{compositor_surface_tests::assert_field_fill, palette::color};
use flea::theme::ratio;

#[gpui::test]
fn password_error_tints_the_resting_and_focused_field(cx: &mut TestAppContext) {
    let (probe, mut cx) = cx.add_window_view(|_, _| CardProbe {
        card: extract_card(&english()).1,
        typeface: typeface(),
        radius: 8.,
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    for focused in [false, true] {
        for error in [false, true] {
            let expected = cx.update(|window, cx| {
                probe.update(cx, |probe, cx| {
                    let super::super::cards::Block::Field(field) = &mut probe.card.body[0] else {
                        panic!("expected the password field");
                    };
                    (field.focused, field.error) = (focused, error);
                    cx.notify();
                });
                let palette = Palette::inherited(&window.text_style(), Theme::default());
                let base = if focused {
                    palette.controls.field_focus
                } else {
                    palette.controls.field
                };
                if error {
                    let fill = if focused {
                        palette.controls.field_error_focus
                    } else {
                        palette.controls.field_error
                    };
                    assert_ne!(fill, base);
                    let fg = color(palette.foreground).quantized();
                    assert!(ratio(fg, color(fill).quantized()) >= 4.5);
                    fill
                } else {
                    base
                }
            });
            assert_field_fill(&mut cx, "op2-field-0", expected);
        }
    }
}
