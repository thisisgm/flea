//! Step press margins and pointer re-entry.
use super::*;

#[test]
fn the_press_margin_is_the_oracles_rounded_two_percent() {
    // DialogButton.qml:78 insetX: round(box.width * (1 - PRESS_SCALE) / 2) with PRESS_SCALE 0.96.
    assert_eq!(
        StandIn::press_margin(100., 1.),
        2.,
        "the board-wide Flash 128GB earns the two-pixel margin"
    );
    assert_eq!(
        StandIn::press_margin(30., 1.),
        1.,
        "the thirty-pixel action earns one pixel top and bottom"
    );
    assert_eq!(StandIn::press_margin(100., 0.), 0., "rest draws no margin");
}

#[test]
fn the_press_wash_paints_inside_the_button_without_adding_a_frame() {
    for live in [true, false] {
        let mut cx = real_cx();
        cx.update(|cx| cx.set_reduce_motion(true));
        let window = cx.open_window(size(px(1100.), px(700.)), |_, _| {
            if live {
                LiveFlash::live_flash_action()
            } else {
                LiveFlash::live_cancel()
            }
        });
        let mut visual = VisualTestContext::from_window(window.into(), &cx);
        visual.run_until_parked();
        let action = if live {
            visual
                .debug_bounds("op2-flash-action")
                .expect("the live step draws its Flash action")
        } else {
            visual
                .debug_bounds("op2-flash-cancel")
                .expect("running draws Cancel")
        };
        visual.simulate_mouse_move(action.center(), None, Modifiers::none());
        visual.run_until_parked();
        visual.simulate_mouse_down(action.center(), MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
        let board_w = f32::from(action.size.width);
        let board_h = f32::from(action.size.height);
        let inset_x = StandIn::press_margin(board_w, 1.);
        let inset_y = StandIn::press_margin(board_h, 1.);
        let press = visual
            .debug_bounds("op2-flash-wash-press")
            .expect("press target");
        let ground = visual.debug_bounds("op2-flash-frame").expect("button fill");
        assert_eq!(press, ground, "a pointer wash has no surrounding frame");
        assert!(f32::from(ground.size.width) >= board_w - 2. * inset_x);
        assert!(f32::from(ground.size.height) >= board_h - 2. * inset_y);
        let (scale, quads) = visual.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            (window.scale_factor(), window.painted_quads())
        });
        let border = if live { crate::controls::EDGE } else { 1. };
        assert!(quads.iter().all(|q| {
            q.bounds != ground.scale(scale)
                || q.border_widths.left.0 == 0.
                || q.border_widths.left.0 == border * scale
        }));
        visual.simulate_mouse_up(action.center(), MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
        assert!(
            visual.debug_bounds("op2-flash-wash-press").is_none(),
            "a release lifts the press wash"
        );
    }
}

#[test]
fn a_press_moved_inside_the_action_keeps_the_press_wash() {
    let mut cx = real_cx();
    let window = cx.open_window(size(px(1100.), px(700.)), |_, _| {
        LiveFlash::live_flash_action()
    });
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.run_until_parked();
    let action = visual
        .debug_bounds("op2-flash-action")
        .expect("the live step draws its Flash action");
    visual.simulate_mouse_move(action.center(), None, Modifiers::none());
    visual.run_until_parked();
    visual.simulate_mouse_down(action.center(), MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("op2-flash-wash-press").is_some(),
        "a press lays the 0.14 ink wash"
    );
    let inside = action.center() + gpui::point(px(3.), px(0.));
    assert!(
        action.contains(&inside),
        "the moved point is still inside the action"
    );
    visual.simulate_mouse_move(inside, Some(MouseButton::Left), Modifiers::none());
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("op2-flash-wash-press").is_some(),
        "DialogButton.qml:32 pressShown: a press held inside the button keeps the press wash"
    );
    visual.simulate_mouse_up(inside, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
}

#[test]
fn a_press_dragged_out_and_back_in_regains_the_press_wash() {
    let mut cx = real_cx();
    let window = cx.open_window(size(px(1100.), px(700.)), |_, _| LiveFlash::two_fitting());
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.run_until_parked();
    let first = visual
        .debug_bounds("op2-flash-drive-0")
        .expect("drive rows carry their selectors");
    visual.simulate_click(first.center(), Modifiers::none());
    visual.run_until_parked();
    let action = visual
        .debug_bounds("op2-flash-action")
        .expect("the live step draws its Flash action");
    let image = visual
        .debug_bounds(SEL_IMAGE_ROW)
        .expect("the image row carries its selector");
    visual.simulate_mouse_move(action.center(), None, Modifiers::none());
    visual.run_until_parked();
    visual.simulate_mouse_down(action.center(), MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("op2-flash-wash-press").is_some(),
        "a press lays the 0.14 ink wash"
    );
    visual.simulate_mouse_move(image.center(), Some(MouseButton::Left), Modifiers::none());
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("op2-flash-wash-press").is_none(),
        "a press dragged outside lays no press wash"
    );
    let back = action.center() + gpui::point(px(-3.), px(0.));
    assert!(
        action.contains(&back),
        "the return point is still inside the action"
    );
    visual.simulate_mouse_move(back, Some(MouseButton::Left), Modifiers::none());
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("op2-flash-wash-press").is_some(),
        "DialogButton.qml:32 pressShown: a press dragged back inside regains the press wash"
    );
    visual.simulate_mouse_up(back, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    window
        .update(&mut cx, |live, _, _| {
            assert!(
                live.sends()
                    .iter()
                    .any(|line| line.contains(r#""c":"flash""#)),
                "a release inside the action after a drag still flashes"
            );
        })
        .unwrap();
}

#[test]
fn the_focused_flash_fill_paints_below_the_rasterized_label() {
    use flea::theme::{ratio, Color};
    use gpui::{AppContext, HeadlessAppContext};
    use std::sync::Arc;

    let mut app = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let window = app
        .open_window(size(px(908.), px(673.)), |window, cx| {
            window.set_scale_factor(1.);
            cx.new(|_| LiveFlash::live_flash_action())
        })
        .unwrap();
    app.run_until_parked();
    let (bounds, fill) = app
        .update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let palette = crate::list::Palette::inherited(
                &window.text_style(),
                crate::palette::Theme::default(),
            );
            let fill = palette.controls.focus;
            let quad = window
                .painted_quads()
                .into_iter()
                .find(|quad| {
                    quad.background.as_solid() == Some(fill) && quad.bounds.size.width.0 > 30.
                })
                .expect("focused Flash fill");
            (quad.bounds, crate::palette::color(fill))
        })
        .unwrap();
    let image = app.capture_screenshot(window.into()).unwrap();
    let left = bounds.left().0.ceil() as u32 + 7;
    let right = bounds.right().0.floor() as u32 - 7;
    let top = bounds.top().0.ceil() as u32 + 5;
    let bottom = bounds.bottom().0.floor() as u32 - 5;
    assert!(
        (top..bottom).any(|y| (left..right).any(|x| {
            let [r, g, b, _] = image.get_pixel(x, y).0.map(|v| f64::from(v) / 255.);
            ratio(fill, Color::rgb(r, g, b)) > 2.
        })),
        "label glyphs must break up the opaque Flash fill"
    );
}
