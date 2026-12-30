use super::{frames, mounted};
use crate::g2::network_shares::{dialog::Focus, view::NetworkView};
use crate::presentation::frame_gate;
use gpui::{point, px, size, Bounds, Entity, TestAppContext, VisualTestContext};

pub(super) fn check(cx: &mut TestAppContext, corner: f32) {
    let (shell, card, mut cx) = mounted(cx, corner, |shell, window, cx| {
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
    cx.update(|window, cx| {
        window.activate_window();
        card.update(cx, |card, cx| card.open(window, cx));
    });
    super::painted(&mut cx);
    cx.advance_clock(std::time::Duration::from_millis(200));
    frames(
        "network-card-protocols-fields-buttons",
        &shell,
        &mut cx,
        corner,
        &[18.],
    );

    let back_tabs = card.read_with(&cx, |card, _| {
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
    assert_action(&card, &mut cx, corner, Focus::Connect, true);
    super::update(&shell, &mut cx, 8. - corner);
    assert_action(&card, &mut cx, 8. - corner, Focus::Connect, true);
    cx.simulate_keystrokes("shift-tab");
    assert_action(&card, &mut cx, 8. - corner, Focus::Cancel, true);
    cx.deactivate_window();
    cx.run_until_parked();
    assert_action(&card, &mut cx, 8. - corner, Focus::Cancel, false);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_action(&card, &mut cx, 8. - corner, Focus::Cancel, true);
}

fn assert_action(
    card: &Entity<NetworkView>,
    cx: &mut VisualTestContext,
    corner: f32,
    action: Focus,
    focused: bool,
) {
    let (scale, quads) = super::painted(cx);
    let (bounds, colors) =
        cx.update(|window, cx| {
            let card = card.read(cx);
            assert_eq!(card.model.focus, action);
            let drawn = card.drawn.borrow();
            let (_, rect) = drawn
                .hits
                .iter()
                .find(|(focus, _)| *focus == action)
                .unwrap();
            for (_, peer) in drawn.hits.iter().filter(|(focus, _)| {
                matches!(focus, Focus::Connect | Focus::Cancel | Focus::Discover)
            }) {
                assert_eq!((rect.y, rect.h), (peer.y, peer.h));
            }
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
            )
        });
    let paint = crate::controls::button_paint(
        colors,
        flea::ui_logic_file_ops::card::ButtonState {
            primary: action == Focus::Connect,
            focused,
            ..Default::default()
        },
    );
    frame_gate::assert_button("Network action", &quads, bounds, scale, corner, &paint);
}

#[gpui::test]
fn vf_frames_network_live(cx: &mut TestAppContext) {
    check(cx, 0.);
}
