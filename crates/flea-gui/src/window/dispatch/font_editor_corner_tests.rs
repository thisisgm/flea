use super::*;
use crate::presentation::frame_gate;
use crate::window::dispatch::preview_tests::{body, opened, sent};

fn apply_corner(shell: &Entity<Shell>, cx: &mut VisualTestContext, radius: f32) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.apply_corner(radius, window, cx)));
}

fn assert_editor_radius(cx: &mut VisualTestContext, font: &Entity<FontView>, radius: f32) {
    let muted = cx.read(|cx| font.read(cx).theme.muted);
    let (scale, quads) = frame_gate::capture(cx);
    let mut editors = quads.iter().filter(|quad| {
        quad.border_widths.top.0 > 0.
            && quad.border_color == muted.opacity(0.42)
            && quad.background.as_solid() == Some(muted.opacity(0.07))
    });
    let editor = editors
        .next()
        .expect("the specimen editor paints its frame");
    assert!(editors.next().is_none(), "one editor frame is painted");
    let corners = editor.corner_radii;
    for corner in [
        corners.top_left,
        corners.top_right,
        corners.bottom_left,
        corners.bottom_right,
    ] {
        assert_eq!(corner.0, radius * scale);
    }
}

#[gpui::test]
fn columns_font_editor_follows_the_live_preview_corner(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, "/files");
    cx.executor().allow_parking();
    cx.update(|window, _| window.activate_window());
    apply_corner(&shell, cx, 8.);
    land(&shell, cx, "/files", vec![font_row("Inter.ttf")], 1);
    let lines = local(&shell, cx, "/files");
    meta(&shell, cx, &lines, "");
    let packed = PackedCode::new();
    answer(
        &shell,
        cx,
        &packed.sheet_reply(field(ask(&lines, "fontlook"), "id")),
    );
    pump(cx);
    let font = column(&shell, cx);
    assert_editor_radius(cx, &font, 8.);
    for radius in [0., 13.] {
        apply_corner(&shell, cx, radius);
        assert_editor_radius(cx, &font, radius);
        assert_eq!(column(&shell, cx).entity_id(), font.entity_id());
        assert!(!drain()
            .iter()
            .any(|line| line.contains(r#""c":"fontlook""#)));
    }
    close(&shell, cx);
}

#[gpui::test]
fn quick_look_font_editor_follows_the_live_preview_corner(cx: &mut TestAppContext) {
    let (shell, cx, mut requests) = opened(cx);
    cx.executor().allow_parking();
    apply_corner(&shell, cx, 8.);
    land(&shell, cx, "/files", vec![font_row("Inter.ttf")], 1);
    cx.update(|window, cx| {
        shell.update(
            cx,
            |shell, cx| assert!(shell.open_quick_look(0, window, cx)),
        );
    });
    draw(cx);
    let asks = sent(&mut requests, "fontlook");
    assert_eq!(asks.len(), 1);
    let id = asks[0]
        .get("id")
        .and_then(flea::jsondoc::Json::as_f64)
        .unwrap() as u64;
    let packed = PackedCode::new();
    assert!(route(&shell, cx, &packed.sheet_reply(id)));
    pump(cx);
    sent(&mut requests, "fontlook");
    let font = |cx: &mut VisualTestContext| match body(&shell, cx) {
        Some(Body::Doc(doc)) => match doc.view {
            View::Font(font) => font,
            _ => panic!("Quick Look mounts a font specimen"),
        },
        _ => panic!("Quick Look mounts a document"),
    };
    let original = font(cx);
    assert_editor_radius(cx, &original, 8.);
    for radius in [0., 13.] {
        apply_corner(&shell, cx, radius);
        assert_editor_radius(cx, &original, radius);
        assert_eq!(font(cx).entity_id(), original.entity_id());
        assert!(sent(&mut requests, "fontlook").is_empty());
    }
    close(&shell, cx);
}
