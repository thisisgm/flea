//! The live popup uses the painted row positions even inside Root's inset card layer.
use super::{
    host::OutputView,
    model::{Action, Card, Focus},
    tests::selected,
};
use crate::{
    g2::context_menus::element::PAINTED,
    window::{
        dispatch::test_shell::land,
        window_controls::tests::{decorate, draw, mounted, requested, CLIENT},
    },
};
use flea::ui_logic_print_convert::{output::Kind, printing::Destination};
use gpui::{
    point, px, size, Bounds, Decorations, Entity, Modifiers, Pixels, TestAppContext,
    VisualTestContext,
};

fn popup(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    PAINTED.with(|painted| painted.borrow_mut().clear());
    draw(cx);
    PAINTED.with(|painted| *painted.borrow().last().expect("printer menu painted"))
}

fn open_print(
    cx: &mut TestAppContext,
    decorations: Decorations,
) -> (
    Entity<crate::state::Shell>,
    Entity<OutputView>,
    VisualTestContext,
) {
    let (shell, mut cx) = mounted(
        cx,
        r#""windowControls":"always","textSize":{"mode":14}"#,
        "list",
    );
    land(&shell, &mut cx, "/files", Vec::new(), 1);
    cx.simulate_resize(size(px(1100.), px(700.)));
    decorate(&mut cx, decorations);
    assert!(shell.update_in(&mut cx, |shell, window, cx| {
        shell.open_output(
            0,
            Action::Print,
            0,
            selected(Kind::Pdf, &["report.pdf"]).files,
            window,
            cx,
        )
    }));
    let view = shell.read_with(&cx, |shell, _| shell.output.view.clone().unwrap());
    (shell, view, cx)
}

fn prepare_printers(view: &Entity<OutputView>, cx: &mut VisualTestContext, count: usize) {
    view.update(cx, |view, cx| {
        let Some(Card::Print(print)) = &mut view.model.card else {
            panic!("Print closed")
        };
        print.queried = true;
        print.pending = None;
        print.printer = "Printer0".into();
        print.printer_name = print.printer.clone();
        print.destinations = (0..count)
            .map(|i| Destination {
                name: format!("Printer{i}"),
                default: i == 0,
            })
            .collect();
        cx.notify();
    });
    draw(cx);
}

#[gpui::test]
fn printer_popup_clicks_the_painted_rows_below_either_titlebar(cx: &mut TestAppContext) {
    for decorations in [CLIENT, Decorations::Server] {
        let (shell, view, mut cx) = open_print(cx, decorations);
        let height = px(700.);
        let band = cx.update(|window, cx| crate::window::title_band::band(window, cx));
        assert_eq!(
            band,
            if decorations == CLIENT {
                px(30.)
            } else {
                px(0.)
            }
        );
        for (count, row) in [(4, 0), (4, 1), (4, 2), (4, 3), (40, 39)] {
            prepare_printers(&view, &mut cx, count);
            let field = cx.debug_bounds("op4-printer").unwrap();
            cx.simulate_click(field.center(), Modifiers::default());
            let mut frame = popup(&mut cx);
            if count > 4 {
                // Only the painted bottom strip is under the pointer. The title band must not
                // make it miss the wheel region or move the final row past the window edge.
                cx.simulate_event(gpui::ScrollEvent {
                    position: point(frame.center().x, frame.bottom() - px(2.)),
                    delta: gpui::ScrollDelta::Lines(point(
                        0.,
                        -(count as f32) * crate::input::PLATFORM_SCROLL_GAIN,
                    )),
                    modifiers: Modifiers::default(),
                    touch_phase: gpui::TouchPhase::Moved,
                    source: gpui::ScrollSource::Pointer,
                });
                frame = popup(&mut cx);
            }
            assert!(frame.top() >= band && frame.bottom() <= height, "{frame:?}");
            let row_center = view.read_with(&cx, |view, _| {
                let menu = view.printer_menu.menu.borrow();
                let card = menu.card.as_ref().unwrap();
                let offset = card.row_screen_top(row) - card.frame.y;
                let center = offset + card.built.metrics.height(&card.entries[row]) as f32 / 2.;
                assert!(
                    offset >= 0. && center < card.frame.h,
                    "row {row} is offscreen"
                );
                frame.top() + px(center)
            });
            let at = point(frame.center().x, row_center);
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.simulate_click(at, Modifiers::default());
            view.read_with(&cx, |view, _| {
                let Some(Card::Print(print)) = &view.model.card else {
                    panic!("Print closed")
                };
                assert_eq!(
                    print.pending_printer,
                    format!("Printer{row}"),
                    "{decorations:?}"
                );
                assert!(!view.printer_menu.opened());
            });
            PAINTED.with(|painted| painted.borrow_mut().clear());
            draw(&mut cx);
            PAINTED.with(|painted| {
                assert!(
                    painted.borrow().is_empty(),
                    "dismissal leaves no ghost frame"
                )
            });
        }
        view.update(&mut cx, |view, cx| {
            let Some(Card::Print(print)) = &mut view.model.card else {
                panic!("Print closed")
            };
            print.pending = None;
            cx.notify();
        });
        draw(&mut cx);
        let field = cx.debug_bounds("op4-printer").unwrap();
        cx.simulate_click(field.center(), Modifiers::default());
        popup(&mut cx);
        if band > px(0.) {
            let buttons = crate::window::window_controls::tests::controls(&shell, &mut cx);
            let minimize = buttons
                .iter()
                .find(|(index, _)| *index == crate::path::chrome::MINIMIZE)
                .unwrap()
                .1;
            cx.simulate_click(minimize.center(), Modifiers::default());
            assert_eq!(requested(&mut cx), ["minimizeWindow"]);
        }
        cx.simulate_keystrokes("escape");
        view.read_with(&cx, |view, _| {
            assert!(view.model.card.is_some(), "Escape dismisses only the menu");
            assert!(!view.printer_menu.opened());
        });
        PAINTED.with(|painted| painted.borrow_mut().clear());
        draw(&mut cx);
        PAINTED.with(|painted| assert!(painted.borrow().is_empty()));
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn printer_popup_paints_above_the_card_and_scrim(cx: &mut TestAppContext) {
    for decorations in [Decorations::Server, CLIENT] {
        let (shell, view, mut cx) = open_print(cx, decorations);
        prepare_printers(&view, &mut cx, 4);
        let field = cx.debug_bounds("op4-printer").unwrap();
        cx.simulate_click(field.center(), Modifiers::none());
        let menu = popup(&mut cx);
        let card = cx.debug_bounds("op4-card").unwrap();
        let scrim = cx.debug_bounds("op4-scrim").unwrap();
        cx.update(|window, cx| {
            let quads = window.painted_quads();
            let scale = window.scale_factor();
            let palette = &view.read(cx).palette;
            let painted = |bounds: Bounds<Pixels>, fill: gpui::Hsla| {
                quads
                    .iter()
                    .rposition(|quad| {
                        quad.bounds == bounds.scale(scale)
                            && quad.background.as_solid() == Some(fill)
                    })
                    .expect("surface was painted")
            };
            let card = painted(card, palette.surface);
            let scrim = painted(
                scrim,
                palette
                    .background
                    .opacity(flea::ui_logic_file_ops::card::scrim_alpha(0)),
            );
            let menu = quads
                .iter()
                .position(|quad| quad.bounds == menu.scale(scale))
                .expect("menu frame was painted");
            assert!(
                menu > card && menu > scrim,
                "{decorations:?}: menu {menu}, card {card}, scrim {scrim}"
            );
        });
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn printer_popup_dismisses_when_the_live_work_area_changes(cx: &mut TestAppContext) {
    let (shell, view, mut cx) = open_print(cx, Decorations::Server);
    prepare_printers(&view, &mut cx, 40);
    let field = cx.debug_bounds("op4-printer").unwrap();
    cx.simulate_click(field.center(), Modifiers::none());
    let before = popup(&mut cx);
    assert!(
        before.top() < px(30.),
        "full menu starts above the future title band"
    );

    let assert_closed = |cx: &mut VisualTestContext| {
        view.update_in(cx, |view, window, _| {
            assert!(!view.printer_menu.opened(), "stale menu remains open");
            assert_eq!(view.model.focus, Some(Focus::Printer));
            assert!(view.focus.is_focused(window));
            let Some(Card::Print(print)) = &view.model.card else {
                panic!("Print closed")
            };
            assert_eq!(print.printer, "Printer0");
            assert!(print.pending.is_none());
        });
        PAINTED.with(|painted| assert!(painted.borrow().is_empty()));
    };
    let handle = cx.update(|window, _| window.window_handle());
    PAINTED.with(|painted| painted.borrow_mut().clear());
    cx.platform()
        .window(handle)
        .unwrap()
        .simulate_decorations_change(CLIENT);
    cx.update(|window, cx| window.draw(cx));
    assert_closed(&mut cx);

    cx.simulate_keystrokes("enter");
    let before = popup(&mut cx);
    assert!(before.top() >= px(30.) && before.bottom() > px(440.));
    PAINTED.with(|painted| painted.borrow_mut().clear());
    cx.simulate_resize(size(px(1100.), px(440.)));
    cx.update(|window, cx| window.draw(cx));
    assert_closed(&mut cx);
    cx.simulate_keystrokes("enter");
    let after = popup(&mut cx);
    assert!(after.top() >= px(30.) && after.bottom() <= px(440.));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn printer_popup_is_the_only_painted_focus_owner_until_dismissed(cx: &mut TestAppContext) {
    for (decorations, other) in [(Decorations::Server, CLIENT), (CLIENT, Decorations::Server)] {
        let (shell, view, mut cx) = open_print(cx, decorations);
        prepare_printers(&view, &mut cx, 4);
        let assert_focus = |cx: &mut VisualTestContext, menu: Option<Bounds<Pixels>>| {
            let field = cx.debug_bounds("op4-printer").unwrap();
            cx.update(|window, cx| {
                let view = view.read(cx);
                assert_eq!(view.model.focus, Some(Focus::Printer));
                assert!(view.focus.is_focused(window));
                assert_eq!(view.printer_menu.opened(), menu.is_some());
                let accent = view.palette.controls.focus;
                let scale = window.scale_factor();
                let quads = window.painted_quads();
                let outline = quads
                    .iter()
                    .filter(|quad| quad.bounds == field.scale(scale) && quad.border_color == accent)
                    .count();
                assert_eq!(
                    outline,
                    usize::from(menu.is_none()),
                    "{decorations:?} {menu:?}"
                );
                if let Some(menu) = menu {
                    let cursors = quads.iter().filter(|quad| {
                        quad.bounds.size.width == px(crate::controls::EDGE).scale(scale)
                            && menu.scale(scale).contains(&quad.bounds.center())
                            && quad.background.as_solid() == Some(accent)
                    });
                    assert_eq!(cursors.count(), 1, "{decorations:?}");
                    let menu = view.printer_menu.menu.borrow();
                    assert_eq!(menu.card.as_ref().unwrap().entries[0].check, Some(true));
                }
            });
        };
        for dismiss in ["escape", "click", "resize", "decoration"] {
            let field = cx.debug_bounds("op4-printer").unwrap();
            cx.simulate_click(field.center(), Modifiers::none());
            let menu = popup(&mut cx);
            assert_focus(&mut cx, Some(menu));
            match dismiss {
                "escape" => cx.simulate_keystrokes("escape"),
                "click" => cx.simulate_click(point(px(10.), px(200.)), Modifiers::none()),
                "resize" => cx.simulate_resize(size(px(1100.), px(660.))),
                "decoration" => {
                    let handle = cx.update(|window, _| window.window_handle());
                    cx.platform()
                        .window(handle)
                        .unwrap()
                        .simulate_decorations_change(other);
                }
                _ => unreachable!(),
            }
            PAINTED.with(|painted| painted.borrow_mut().clear());
            cx.update(|window, cx| window.draw(cx));
            PAINTED.with(|painted| assert!(painted.borrow().is_empty(), "{dismiss}"));
            assert_focus(&mut cx, None);
        }
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}
