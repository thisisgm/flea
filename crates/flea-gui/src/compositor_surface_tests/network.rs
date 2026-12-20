use super::{frames, mounted};
use crate::g2::network_shares::{dialog::Focus, view::NetworkView};
use crate::presentation::frame_gate;
use gpui::{point, px, size, Bounds, Entity, TestAppContext, VisualTestContext};

pub(super) fn check(cx: &mut TestAppContext, corner: f32) {
    let (shell, card, cx) = mounted(cx, corner, |shell, window, cx| {
        shell.mount_rail(cx);
        shell.ensure_network(window, cx);
        shell
            .rail
            .as_ref()
            .unwrap()
            .network
            .as_ref()
            .unwrap()
            .card
            .clone()
    });
    cx.simulate_resize(size(px(1100.), px(800.)));
    cx.update(|window, cx| card.update(cx, |card, cx| card.open(window, cx)));
    super::painted(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    frames(
        "network-card-protocols-fields-buttons",
        &shell,
        cx,
        corner,
        &[18.],
    );

    let back_tabs = card.read_with(cx, |card, _| {
        card.model
            .ring()
            .iter()
            .position(|&focus| focus == card.model.focus)
            .unwrap()
            + 1
    });
    for _ in 0..back_tabs {
        cx.simulate_keystrokes("shift-tab");
    }
    assert_connect(&card, cx, corner);
    super::update(&shell, cx, 8. - corner);
    assert_connect(&card, cx, 8. - corner);
}

fn assert_connect(card: &Entity<NetworkView>, cx: &mut VisualTestContext, corner: f32) {
    let (scale, quads) = super::painted(cx);
    let (bounds, colors, theme) = cx.update(|window, cx| {
        let card = card.read(cx);
        assert_eq!(card.model.focus, Focus::Connect);
        let drawn = card.drawn.borrow();
        let (_, rect) = drawn
            .hits
            .iter()
            .find(|(focus, _)| *focus == Focus::Connect)
            .unwrap();
        let bounds = Bounds::new(
            point(px(drawn.origin.0 + rect.x), px(drawn.origin.1 + rect.y)),
            size(px(rect.w), px(rect.h)),
        );
        (
            Bounds::from_corners(
                window.pixel_snap_point(bounds.origin),
                window.pixel_snap_point(bounds.bottom_right()),
            )
            .scale(scale),
            card.palette.controls,
            *cx.global::<crate::palette::Theme>(),
        )
    });
    assert!(
        quads.iter().any(|quad| {
            quad.bounds == bounds
                && quad.background.as_solid() == Some(colors.focus)
                && quad.border_color == colors.on_accent
                && frame_gate::assert_filled_button_ring(
                    "network Connect",
                    quad,
                    &quads,
                    scale,
                    corner,
                    theme,
                )
        }),
        "focused Connect must paint the primary fill and focus ring at {bounds:?}"
    );
}

#[gpui::test]
fn vf_frames_network_live(cx: &mut TestAppContext) {
    check(cx, 0.);
}
