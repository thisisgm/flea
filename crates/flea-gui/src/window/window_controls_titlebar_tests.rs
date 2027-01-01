//! The header as the window's own title bar: its spacing, corners, names, focus plate and quiet states.
use super::*;
use crate::path::chrome::Sizes;
use gpui::{point, px, size, Hsla, Modifiers, MouseButton, Point};
use std::time::Duration;

const ALWAYS: &str = r#""windowControls":"always""#;
const LAYOUTS: [&str; 3] = [
    ":minimize,maximize,close",
    "close,minimize,maximize:",
    "close:minimize,maximize",
];

fn framed(cx: &mut TestAppContext, text: u8, layout: &str) -> (Entity<Shell>, VisualTestContext) {
    let display = format!(r#"{ALWAYS},"textSize":{{"mode":{text}}}"#);
    let (shell, mut cx) = mounted(cx, &display, "list");
    let layout = Layout::parse(layout).unwrap();
    cx.update(|_, cx| cx.set_global(layout));
    decorate(&mut cx, CLIENT);
    (shell, cx)
}

fn mirror(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let catalog = drive::catalog("ar");
    shell.update(cx, |shell, cx| {
        let revision = 2;
        shell.apply_locale(crate::window::locale::Snapshot { revision, catalog }, cx)
    });
    draw(cx);
    assert!(cx.update(|window, _| window.layout_mirrored()));
}

/// The painted side of a logical point.
fn painted(cx: &mut VisualTestContext, at: Point<Pixels>) -> Point<Pixels> {
    cx.update(|window, _| match window.layout_mirrored() {
        true => point(window.viewport_size().width - at.x, at.y),
        false => at,
    })
}

fn bounds_of(shell: &Entity<Shell>, cx: &mut VisualTestContext, index: usize) -> Bounds<Pixels> {
    let drawn = controls(shell, cx);
    let found = drawn.iter().find(|(other, _)| *other == index);
    found
        .unwrap_or_else(|| panic!("control {index} is not drawn"))
        .1
}

/// The solid and framed quads painted in the header, in logical pixels: box, fill, frame colour and frame width.
fn quads(cx: &mut VisualTestContext) -> Vec<(Bounds<Pixels>, Option<Hsla>, Hsla, f32)> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        let logical = quads.iter().map(|quad| {
            let (at, side) = (quad.bounds.origin, quad.bounds.size);
            let place = |value: gpui::ScaledPixels| px(value.as_f32() / scale);
            (
                Bounds::new(
                    point(place(at.x), place(at.y)),
                    size(place(side.width), place(side.height)),
                ),
                quad.background.as_solid(),
                quad.border_color,
                quad.border_widths.top.as_f32() / scale,
            )
        });
        logical.collect()
    })
}

#[gpui::test]
fn every_gap_beside_the_buttons_is_the_toolbars_own(cx: &mut TestAppContext) {
    for text in [14, 20] {
        for layout in LAYOUTS {
            let (shell, mut cx) = framed(cx, text, layout);
            for width in [1280., 640.] {
                cx.simulate_resize(size(px(width), px(720.)));
                draw(&mut cx);
                let case = format!("text {text}, {width}, {layout}");
                let gap =
                    bounds_of(&shell, &mut cx, 6).left() - bounds_of(&shell, &mut cx, 5).right();
                let mark = cx.update(|_, cx| Sizes::at(&shell.read(cx).active_typeface()).mark);
                // Controls and hairlines in one row, left to right; the path is the only stretch between them.
                let mut row: Vec<_> = controls(&shell, &mut cx);
                let hairs = quads(&mut cx).into_iter().filter(|(at, ..)| {
                    at.size.width == px(1.)
                        && (at.size.height - px(mark - 1.)).abs() < px(0.6)
                        && at.bottom() < px(60.)
                });
                row.extend(hairs.map(|(at, ..)| (99, at)));
                row.sort_by(|a, b| a.1.left().partial_cmp(&b.1.left()).unwrap());
                let mut around = 0;
                for pair in row.windows(2) {
                    let window_side = |index: usize| (MINIMIZE..=CLOSE).contains(&index);
                    let near = |at: usize| window_side(pair[at].0) || pair[at].0 == 99;
                    if (pair[0].0, pair[1].0) == (1, 2) {
                        continue;
                    }
                    let space = pair[1].1.left() - pair[0].1.right();
                    assert!(
                        (space - gap).abs() < px(0.51),
                        "{case}: {space} not {gap}, {pair:?}"
                    );
                    around += usize::from(near(0) || near(1));
                }
                assert!(around > 6, "{case}: {row:?}");
            }
            shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
        }
    }
}

/// The outermost button each layout puts at the window's left and right corners, left to right.
fn corners(layout: &str) -> [Option<usize>; 2] {
    let layout = Layout::parse(layout).unwrap();
    [
        layout.leading.into_iter().flatten().next(),
        layout.trailing.into_iter().flatten().last(),
    ]
}

#[gpui::test]
fn the_window_corner_pixel_belongs_to_the_outermost_button(cx: &mut TestAppContext) {
    for text in [14, 20] {
        for layout in LAYOUTS {
            for mirrored in [false, true] {
                let (shell, mut cx) = framed(cx, text, layout);
                if mirrored {
                    mirror(&shell, &mut cx);
                }
                let width = cx.update(|window, _| window.viewport_size().width);
                let ends = [px(0.), width - px(0.5)];
                // Close last: it ends the window.
                let mut wanted: Vec<_> = corners(layout).into_iter().zip(ends).collect();
                wanted.sort_by_key(|(index, _)| *index);
                for (index, x) in wanted {
                    let Some(index) = index else { continue };
                    let case = format!("text {text}, {layout}, mirrored {mirrored}, {index}");
                    // The corner is reached by a wider hit box; the plate keeps the toolbar's end padding.
                    let slot = |index| bounds_of(&shell, &mut cx, index).size.width;
                    let [outer, list] = [index, 5].map(slot);
                    assert!(outer >= list + px(5.), "{case}: {outer} beside {list}");
                    let at = painted(&mut cx, point(x, px(0.)));
                    let at = point(at.x.min(width - px(0.5)), at.y);
                    cx.simulate_mouse_move(at, None, Modifiers::default());
                    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
                    // A press dragged off the corner does nothing.
                    let away = point(width / 2., px(300.));
                    cx.simulate_mouse_move(away, Some(MouseButton::Left), Modifiers::default());
                    cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::default());
                    assert!(
                        requested(&mut cx).is_empty() && !drive::closing(&shell, &mut cx),
                        "{case}"
                    );
                    cx.simulate_click(at, Modifiers::default());
                    cx.run_until_parked();
                    match index {
                        CLOSE => assert!(drive::closing(&shell, &mut cx), "{case}"),
                        MAXIMIZE => assert_eq!(requested(&mut cx), ["toggleMaximize"], "{case}"),
                        _ => assert_eq!(requested(&mut cx), ["toggleFullscreen"], "{case}"),
                    }
                }
                shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
            }
        }
    }
}

#[gpui::test]
fn every_tooltip_hangs_below_the_toolbar_inside_the_window(cx: &mut TestAppContext) {
    for text in [14, 20] {
        for mirrored in [false, true] {
            let (shell, mut cx) = framed(cx, text, LAYOUTS[0]);
            if mirrored {
                mirror(&shell, &mut cx);
            }
            let window = cx.update(|window, _| window.viewport_size());
            let drawn = controls(&shell, &mut cx);
            for index in [
                crate::path::chrome::PREVIEW,
                MINIMIZE,
                MAXIMIZE,
                FULLSCREEN,
                CLOSE,
            ] {
                assert!(
                    drawn.iter().any(|(drawn, _)| *drawn == index),
                    "control {index} is not drawn"
                );
            }
            for (index, slot) in drawn {
                for y in [slot.top() + px(1.), slot.center().y, slot.bottom() - px(1.)] {
                    let at = painted(&mut cx, point(slot.center().x, y));
                    cx.simulate_mouse_move(at, None, Modifiers::default());
                    cx.advance_clock(Duration::from_millis(700));
                    draw(&mut cx);
                    let case = format!("text {text}, mirrored {mirrored}, {index} at {y}");
                    let tip = cx.debug_bounds("chrome-tip");
                    let tip = tip.unwrap_or_else(|| panic!("{case}: no tooltip"));
                    assert!(tip.top() >= slot.bottom() + px(1.), "{case}: {tip:?}");
                    assert!(tip.top() <= slot.bottom() + px(4.), "{case}: {tip:?}");
                    assert!(
                        tip.left() >= px(0.) && tip.right() <= window.width,
                        "{case}"
                    );
                    let away = point(window.width / 2., px(300.));
                    cx.simulate_mouse_move(away, None, Modifiers::default());
                    draw(&mut cx);
                    assert!(cx.debug_bounds("chrome-tip").is_none(), "{case}");
                }
            }
            shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
        }
    }
}

#[gpui::test]
fn keyboard_focus_uses_only_a_borderless_tonal_plate(cx: &mut TestAppContext) {
    use crate::theme_gate::contrast::contrast;
    let (shell, mut cx) = framed(cx, 14, LAYOUTS[0]);
    for (name, theme) in drive::themes() {
        cx.update(|_, cx| cx.set_global(theme));
        let colors = crate::controls::Colors::for_theme(theme, theme.background, theme.foreground);
        let focus = crate::controls::button_paint(
            colors,
            flea::ui_logic_file_ops::card::ButtonState {
                focused: true,
                ..Default::default()
            },
        );
        for index in [5, 9, MINIMIZE, MAXIMIZE, FULLSCREEN, CLOSE] {
            shell.update_in(&mut cx, |shell, window, cx| {
                let handle = shell.chrome.view.as_ref().unwrap().read(cx).focus[index].clone();
                window.focus(&handle, cx);
            });
            draw(&mut cx);
            let slot = bounds_of(&shell, &mut cx, index);
            let ink = shell.read_with(&cx, |shell, cx| {
                let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
                chrome.frame.borrow().controls[index].mark_ink.unwrap()
            });
            let (plate, ..) = quads(&mut cx)
                .into_iter()
                .find(|(at, fill, _, _)| slot.contains(&at.center()) && *fill == Some(focus.ground))
                .unwrap_or_else(|| panic!("{name}, {index}: missing focus plate"));
            cx.update(|window, _| {
                let scale = window.scale_factor();
                assert!(
                    window
                        .painted_quads()
                        .iter()
                        .filter(|quad| { quad.bounds == plate.scale(scale) })
                        .all(|quad| quad.border_widths == gpui::Edges::all(px(0.).scale(scale))),
                    "{name}, {index}: the focus plate has a border"
                );
            });
            assert_eq!(ink, focus.label, "{name}, {index}");
            assert!(contrast(ink, focus.ground) >= 4.5, "{name}, {index}: mark");
            assert!(
                contrast(focus.ground, theme.chrome()) >= 1.45,
                "{name}, {index}: plate"
            );
        }
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_window_mark_and_its_plate_share_one_centre(cx: &mut TestAppContext) {
    for text in [12, 14, 20] {
        let (shell, mut cx) = framed(cx, text, LAYOUTS[0]);
        for index in [MINIMIZE, MAXIMIZE, FULLSCREEN, CLOSE] {
            let slot = bounds_of(&shell, &mut cx, index);
            cx.simulate_mouse_move(slot.center(), None, Modifiers::default());
            draw(&mut cx);
            let mark = shell.read_with(&cx, |shell, cx| {
                let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
                let bounds = chrome.frame.borrow().controls[index].mark_bounds;
                bounds.unwrap()
            });
            let plate = quads(&mut cx).into_iter().find(|(at, ..)| {
                slot.contains(&at.center())
                    && at.size.width == at.size.height
                    && at.size.width >= mark.size.width
            });
            let (plate, ..) = plate.unwrap_or_else(|| panic!("text {text}, {index}: no plate"));
            assert_eq!(plate.center(), mark.center(), "text {text}, {index}");
        }
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn fullscreen_turns_maximize_off_in_place(cx: &mut TestAppContext) {
    let (shell, mut cx) = framed(cx, 14, LAYOUTS[0]);
    let before = controls(&shell, &mut cx);
    cx.simulate_keystrokes("f11");
    draw(&mut cx);
    assert_eq!(requested(&mut cx), ["toggleFullscreen"]);
    assert_eq!(
        controls(&shell, &mut cx),
        before,
        "no button moves under the pointer"
    );
    let press = |cx: &mut VisualTestContext, index| {
        let at = bounds_of(&shell, cx, index).center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
        requested(cx)
    };
    assert!(
        press(&mut cx, MAXIMIZE).is_empty(),
        "nothing to maximize in fullscreen"
    );
    assert_eq!(press(&mut cx, FULLSCREEN), ["toggleFullscreen"]);
    draw(&mut cx);
    assert_eq!(press(&mut cx, MAXIMIZE), ["toggleMaximize"]);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn an_unfocused_window_quiets_its_marks_and_keeps_them_readable(cx: &mut TestAppContext) {
    use crate::theme_gate::contrast::contrast;
    let (shell, mut cx) = framed(cx, 14, LAYOUTS[0]);
    let inks = |cx: &mut VisualTestContext| {
        draw(cx);
        shell.read_with(cx, |shell, cx| {
            let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
            let frame = chrome.frame.borrow();
            [MINIMIZE, MAXIMIZE, FULLSCREEN, CLOSE].map(|at| frame.controls[at].mark_ink.unwrap())
        })
    };
    for (name, theme) in drive::themes() {
        cx.update(|_, cx| cx.set_global(theme));
        assert_eq!(
            inks(&mut cx),
            [theme.foreground; 4],
            "{name}: the window in use"
        );
    }
    cx.deactivate_window();
    for (name, theme) in drive::themes() {
        cx.update(|_, cx| cx.set_global(theme));
        for ink in inks(&mut cx) {
            assert_ne!(ink, theme.foreground, "{name}");
            let got = contrast(ink, theme.chrome());
            assert!(got >= 3., "{name}: {got:.2}");
        }
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[path = "window_controls_card_tests.rs"]
mod cards;
#[path = "window_controls_tip_tests.rs"]
mod tips;
