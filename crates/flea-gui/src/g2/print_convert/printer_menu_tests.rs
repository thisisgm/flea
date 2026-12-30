use super::{
    controls::Control,
    host::OutputView,
    model::{Action, Card, Focus},
    tests::selected,
};
use flea::ui_logic_print_convert::{output::Kind, printing::Destination};
use gpui::TestAppContext;
use std::sync::Arc;

#[gpui::test]
fn op4_printer_popup_uses_shared_menu_without_resizing_or_dismissing_the_card(
    cx: &mut TestAppContext,
) {
    let (view, mut vcx) = cx.add_window_view(|window, cx| {
        let p =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.),
            cx,
        )
    });
    vcx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
    view.update_in(&mut vcx, |view, window, cx| {
        view.open(
            Action::Print,
            selected(Kind::Pdf, &["report.pdf"]),
            window,
            cx,
        );
        let Some(Card::Print(p)) = &mut view.model.card else {
            panic!()
        };
        p.queried = true;
        p.pending = None;
        p.printer = "Printer0".into();
        p.printer_name = p.printer.clone();
        p.destinations = (0..256)
            .map(|i| Destination {
                name: format!("Printer{i}"),
                default: i == 0,
            })
            .collect();
        cx.notify();
    });
    vcx.run_until_parked_with_frame();
    let before = vcx.debug_bounds("op4-card").unwrap();
    let printer = vcx.debug_bounds("op4-printer").unwrap();
    let at = printer.center();
    vcx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::default());
    vcx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::default());
    vcx.run_until_parked_with_frame();
    assert_eq!(vcx.debug_bounds("op4-card").unwrap(), before);
    view.read_with(&vcx, |view, _| {
        assert!(view.printer_menu.opened());
        let menu = view.printer_menu.menu.borrow();
        let card = menu.card.as_ref().unwrap();
        assert_eq!(card.entries.len(), 256);
        assert!(card.frame.h < 700.);
        assert_eq!(card.entries[0].check, Some(true));
        assert_eq!(card.built.lines[0].word.as_ref().unwrap().text, "default");
    });
    vcx.simulate_keystrokes("escape");
    assert!(view.read_with(&vcx, |view, _| view.model.card.is_some()
        && !view.printer_menu.opened()));
    view.update_in(&mut vcx, |view, window, cx| {
        view.activate(Control::Field(Focus::Printer), window, cx)
    });
    vcx.simulate_keystrokes("down enter");
    assert!(view.read_with(&vcx, |view, _| matches!(&view.model.card, Some(Card::Print(p)) if p.pending_printer == "Printer1" && p.pending.is_some())));
    assert!(view.read_with(&vcx, |view, _| !view.printer_menu.opened()
        && view.model.run.is_none()));
    // A popup choice captured before the source generation moved cannot target another activation.
    view.update_in(&mut vcx, |view, window, cx| {
        if let Some(Card::Print(p)) = &mut view.model.card {
            p.pending = None;
        }
        view.activate(Control::Field(Focus::Printer), window, cx);
        view.model.selection.as_mut().unwrap().generation += 1;
    });
    vcx.simulate_keystrokes("down enter");
    assert!(view.read_with(
        &vcx,
        |view, _| matches!(&view.model.card, Some(Card::Print(p)) if p.pending.is_none())
    ));
    view.update_in(&mut vcx, |view, window, cx| {
        view.activate(Control::Field(Focus::Printer), window, cx);
    });
    vcx.run_until_parked_with_frame();
    let second = view.read_with(&vcx, |view, _| {
        let menu = view.printer_menu.menu.borrow();
        let card = menu.card.as_ref().unwrap();
        gpui::point(
            gpui::px(card.frame.x + 40.),
            gpui::px(card.row_screen_top(1) + 18.),
        )
    });
    vcx.simulate_mouse_down(second, gpui::MouseButton::Left, gpui::Modifiers::default());
    vcx.simulate_mouse_up(second, gpui::MouseButton::Left, gpui::Modifiers::default());
    assert!(view.read_with(&vcx, |view, _| matches!(&view.model.card, Some(Card::Print(p)) if p.pending_printer == "Printer1" && p.pending.is_some())));
    view.update_in(&mut vcx, |view, window, cx| {
        if let Some(Card::Print(p)) = &mut view.model.card {
            p.pending = None;
        }
        view.activate(Control::Field(Focus::Printer), window, cx);
    });
    vcx.run_until_parked();
    let outside = gpui::point(gpui::px(1.), gpui::px(1.));
    vcx.simulate_mouse_down(outside, gpui::MouseButton::Left, gpui::Modifiers::default());
    vcx.simulate_mouse_up(outside, gpui::MouseButton::Left, gpui::Modifiers::default());
    assert!(view.read_with(&vcx, |view, _| view.model.card.is_some()
        && !view.printer_menu.opened()));
    view.update_in(&mut vcx, |view, window, cx| {
        view.activate(Control::Field(Focus::Printer), window, cx);
        view.model.backend_died(&view.catalog);
        view.flush(cx);
        assert!(!view.printer_menu.opened());
    });
    vcx.simulate_keystrokes("escape");
    assert!(view.read_with(&vcx, |view, _| view.model.card.is_none()));
}

#[gpui::test]
fn op4_printer_menu_resolves_its_inherited_roles_once_across_frames(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let theme = crate::palette::Theme::default();
    assert_ne!(
        theme.surface, theme.background,
        "the menu must stand on an inherited ground"
    );
    let (view, mut vcx) = cx.add_window_view(|window, cx| {
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_theme(&window.text_style(), theme, 8.),
            cx,
        )
    });
    vcx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
    view.update_in(&mut vcx, |view, window, cx| {
        view.open(
            Action::Print,
            selected(Kind::Pdf, &["report.pdf"]),
            window,
            cx,
        );
        let Some(Card::Print(p)) = &mut view.model.card else {
            panic!()
        };
        p.queried = true;
        p.pending = None;
        p.printer = "Printer0".into();
        p.printer_name = p.printer.clone();
        p.destinations = (0..2)
            .map(|i| Destination {
                name: format!("Printer{i}"),
                default: i == 0,
            })
            .collect();
        cx.notify();
    });
    vcx.run_until_parked_with_frame();
    crate::palette::forget_inherited();
    // Debug selectors are compiled out of release tests, so open through the control, as a key would.
    view.update_in(&mut vcx, |view, window, cx| {
        view.activate(Control::Field(Focus::Printer), window, cx)
    });
    vcx.run_until_parked_with_frame();
    assert!(view.read_with(&vcx, |view, _| view.printer_menu.opened()));
    let resolves = || crate::palette::INHERITED_RESOLVES.get();
    assert_eq!(
        resolves(),
        1,
        "opening the menu resolves its inherited roles exactly once"
    );
    for _ in 0..5 {
        vcx.update(|window, _| window.refresh());
        vcx.run_until_parked_with_frame();
    }
    assert_eq!(resolves(), 1, "a repaint resolved the theme again");
}

#[gpui::test]
fn trash_font_printer_menu_opens_in_the_window_face(cx: &mut TestAppContext) {
    let mut face = crate::list::Typeface::omarchy_default();
    face.font.family = "Noto Sans Mono".into();
    cx.update(|cx| cx.set_global(face));
    let (view, mut vcx) = cx.add_window_view(|window, cx| {
        let p =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.),
            cx,
        )
    });
    vcx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
    view.update_in(&mut vcx, |view, window, cx| {
        view.open(
            Action::Print,
            selected(Kind::Pdf, &["report.pdf"]),
            window,
            cx,
        );
        let Some(Card::Print(p)) = &mut view.model.card else {
            panic!()
        };
        p.queried = true;
        p.pending = None;
        p.printer = "Printer0".into();
        p.printer_name = p.printer.clone();
        p.destinations = (0..2)
            .map(|i| Destination {
                name: format!("Printer{i}"),
                default: i == 0,
            })
            .collect();
        cx.notify();
    });
    vcx.run_until_parked_with_frame();
    view.update_in(&mut vcx, |view, window, cx| {
        view.activate(Control::Field(Focus::Printer), window, cx)
    });
    vcx.run_until_parked();
    view.read_with(&vcx, |view, _| {
        let menu = view.printer_menu.menu.borrow();
        let card = menu.card.as_ref().expect("the printer menu opened");
        assert_eq!(
            card.built.typeface.font.family.as_ref(),
            "Noto Sans Mono",
            "the printer menu opens in the face the window draws"
        );
    });
}

// A right press over a destination closes the popup without choosing it; one notch down steps one row down.
#[gpui::test]
fn printer_menu_right_press_dismisses_and_wheel_steps_down(cx: &mut TestAppContext) {
    let (view, mut vcx) = cx.add_window_view(|window, cx| {
        let p =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.),
            cx,
        )
    });
    vcx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
    view.update_in(&mut vcx, |view, window, cx| {
        view.open(Action::Print, selected(Kind::Pdf, &["a.pdf"]), window, cx);
        let Some(Card::Print(p)) = &mut view.model.card else {
            panic!()
        };
        (p.queried, p.pending, p.printer) = (true, None, "Printer0".into());
        p.printer_name = p.printer.clone();
        p.destinations = (0..8)
            .map(|i| Destination {
                name: format!("Printer{i}"),
                default: i == 0,
            })
            .collect();
        cx.notify();
    });
    let open = |vcx: &mut gpui::VisualTestContext| {
        view.update_in(vcx, |view, window, cx| {
            view.activate(Control::Field(Focus::Printer), window, cx)
        });
        vcx.run_until_parked_with_frame();
        view.read_with(vcx, |view, _| {
            let menu = view.printer_menu.menu.borrow();
            let card = menu.card.as_ref().expect("the printer menu opened");
            let at = (card.frame.x + 40., card.row_screen_top(2) + 18.);
            (gpui::point(gpui::px(at.0), gpui::px(at.1)), card.cursor)
        })
    };
    vcx.run_until_parked_with_frame();
    for button in [gpui::MouseButton::Right, gpui::MouseButton::Middle] {
        let (row, _) = open(&mut vcx);
        vcx.simulate_mouse_move(row, None, gpui::Modifiers::default());
        vcx.simulate_mouse_down(row, button, gpui::Modifiers::default());
        vcx.simulate_mouse_up(row, button, gpui::Modifiers::default());
        assert!(view.read_with(&vcx, |view, _| !view.printer_menu.opened()
            && matches!(&view.model.card, Some(Card::Print(p)) if p.pending.is_none())));
    }
    let (row, before) = open(&mut vcx);
    let before = before.expect("the popup opens on a row");
    vcx.simulate_event(gpui::ScrollEvent {
        position: row,
        delta: gpui::ScrollDelta::Lines(gpui::point(0., -crate::input::PLATFORM_SCROLL_GAIN)),
        modifiers: gpui::Modifiers::default(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    let after = view.read_with(&vcx, |view, _| {
        view.printer_menu
            .menu
            .borrow()
            .card
            .as_ref()
            .and_then(|card| card.cursor)
    });
    assert_eq!(after, Some(before + 1), "one notch down steps one row down");
}

#[gpui::test]
fn changing_printers_restores_printer_focus_after_reply(cx: &mut gpui::TestAppContext) {
    let (view, mut vcx) = cx.add_window_view(|window, cx| {
        let p =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.),
            cx,
        )
    });
    let ticket = view.update_in(&mut vcx, |view, window, cx| {
        view.open(Action::Print, selected(Kind::Pdf, &["a.pdf"]), window, cx);
        let Some(Card::Print(p)) = &mut view.model.card else {
            panic!()
        };
        (p.queried, p.pending, p.printer) = (true, None, "Printer0".into());
        p.printer_name = p.printer.clone();
        p.destinations = (0..2)
            .map(|i| Destination {
                name: format!("Printer{i}"),
                default: i == 0,
            })
            .collect();
        view.model.opening_focus = false;
        view.model.focus = Some(Focus::Printer);
        view.model.query_printer(Some(1));
        view.model.reconcile_focus();
        assert_eq!(view.model.focus, Some(Focus::Cancel));
        let Some(Card::Print(p)) = &view.model.card else {
            panic!()
        };
        p.pending.expect("printer switch query is pending").request
    });
    let reply = flea::jsondoc::parse(&format!(
        r#"{{"t":"printers","id":{ticket},"ok":true,"printer":"Printer1","printerName":"Printer1","destinations":[{{"name":"Printer0","default":true}},{{"name":"Printer1","default":false}}],"duplex":false,"twoSided":false,"color":false,"grayscale":false,"setupArgv":[]}}"#
    ))
    .unwrap();
    view.update_in(&mut vcx, |view, _window, _cx| {
        assert!(view
            .model
            .printer_reply(&reply, &crate::test_catalogs::english()));
        assert_eq!(
            view.model.focus,
            Some(Focus::Printer),
            "printer reply restores keyboard focus to the printer control"
        );
    });
}
