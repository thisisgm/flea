//! The live popup uses the painted row positions even inside Root's inset card layer.
use super::{
    model::{Action, Card},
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
    point, px, size, Bounds, Decorations, Modifiers, Pixels, TestAppContext, VisualTestContext,
};

fn popup(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    PAINTED.with(|painted| painted.borrow_mut().clear());
    draw(cx);
    PAINTED.with(|painted| *painted.borrow().last().expect("printer menu painted"))
}

#[gpui::test]
fn printer_popup_clicks_the_painted_rows_below_either_titlebar(cx: &mut TestAppContext) {
    for decorations in [CLIENT, Decorations::Server] {
        let (shell, cx) = mounted(
            cx,
            r#""windowControls":"always","textSize":{"mode":14}"#,
            "list",
        );
        land(&shell, cx, "/files", Vec::new(), 1);
        let height = px(700.);
        cx.simulate_resize(size(px(1100.), height));
        decorate(cx, decorations);
        let band = cx.update(|window, cx| crate::window::title_band::band(window, cx));
        assert_eq!(
            band,
            if decorations == CLIENT {
                px(30.)
            } else {
                px(0.)
            }
        );
        assert!(shell.update_in(cx, |shell, window, cx| {
            shell.open_output(
                0,
                Action::Print,
                0,
                selected(Kind::Pdf, &["report.pdf"]).files,
                window,
                cx,
            )
        }));
        let view = shell.read_with(cx, |shell, _| shell.output.view.clone().unwrap());
        for (count, row) in [(4, 0), (4, 1), (4, 2), (4, 3), (40, 39)] {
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
            let field = cx.debug_bounds("op4-printer").unwrap();
            cx.simulate_click(field.center(), Modifiers::default());
            let mut frame = popup(cx);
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
                frame = popup(cx);
            }
            assert!(frame.top() >= band && frame.bottom() <= height, "{frame:?}");
            let row_center = view.read_with(cx, |view, _| {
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
            view.read_with(cx, |view, _| {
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
            draw(cx);
            PAINTED.with(|painted| {
                assert!(
                    painted.borrow().is_empty(),
                    "dismissal leaves no ghost frame"
                )
            });
        }
        view.update(cx, |view, cx| {
            let Some(Card::Print(print)) = &mut view.model.card else {
                panic!("Print closed")
            };
            print.pending = None;
            cx.notify();
        });
        draw(cx);
        let field = cx.debug_bounds("op4-printer").unwrap();
        cx.simulate_click(field.center(), Modifiers::default());
        popup(cx);
        if band > px(0.) {
            let buttons = crate::window::window_controls::tests::controls(&shell, cx);
            let minimize = buttons
                .iter()
                .find(|(index, _)| *index == crate::path::chrome::MINIMIZE)
                .unwrap()
                .1;
            cx.simulate_click(minimize.center(), Modifiers::default());
            assert_eq!(requested(cx), ["minimizeWindow"]);
        }
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |view, _| {
            assert!(view.model.card.is_some(), "Escape dismisses only the menu");
            assert!(!view.printer_menu.opened());
        });
        PAINTED.with(|painted| painted.borrow_mut().clear());
        draw(cx);
        PAINTED.with(|painted| assert!(painted.borrow().is_empty()));
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}
