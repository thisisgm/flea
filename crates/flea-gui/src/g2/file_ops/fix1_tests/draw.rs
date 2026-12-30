use super::*;

#[gpui::test]
fn the_field_label_is_tracked_1_2px_per_letter(cx: &mut TestAppContext) {
    let (overlay, mut vcx) = overlay(cx);
    overlay.update(&mut vcx, |o, cx| {
        o.model.copy_to(3, false, "/home/u");
        cx.notify();
    });
    vcx.run_until_parked_with_frame();
    let label = vcx
        .debug_bounds("op1-field-label-text")
        .expect("label drawn");
    let text = "Destination folder";
    let plain = vcx.update(|window, _| {
        let style = window.text_style();
        let run = gpui::TextRun {
            len: text.len(),
            font: style.font(),
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(text.into(), gpui::px(12.), &[run], None)
            .width
    });
    let want = f32::from(plain) + 1.2 * text.chars().count() as f32;
    assert!(
        (f32::from(label.size.width) - want).abs() <= 1.,
        "label {} want {want}",
        f32::from(label.size.width)
    );
    assert_eq!(f32::from(label.size.height), 14.);
}

// r1-10
