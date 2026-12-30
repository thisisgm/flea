use super::{
    host::OutputView,
    model::{Action, Card, Focus},
    tests::selected,
};
use flea::ui_logic_print_convert::output::Kind;
use gpui::TestAppContext;
use std::sync::Arc;

#[gpui::test]
fn combine_reorders_painted_filename_fallback_and_keeps_identity(cx: &mut TestAppContext) {
    let (view, mut visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let theme = crate::palette::Theme::default();
        let p = crate::list::Palette::inherited(&window.text_style(), theme);
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.),
            cx,
        )
    });
    visual.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(800.)));
    view.update_in(&mut visual, |view, window, cx| {
        assert!(view.open(
            Action::Combine,
            selected(Kind::Image, &["a.png", "b.png", "c.png"]),
            window,
            cx
        ));
        view.model.focus = Some(Focus::Submit);
        view.model.tab(false);
        assert_eq!(view.model.focus, Some(Focus::Preview));
        cx.notify();
    });
    visual.run_until_parked_with_frame();
    view.read_with(&visual, |view, _| {
        assert!(view.thumbnails.is_empty());
        let preview = view.preview.borrow();
        assert_eq!(preview.marked, Some(0));
        assert_eq!(preview.items.len(), 3);
        for (index, bounds) in &preview.items {
            assert_eq!(preview.hit(bounds.center()), Some(*index));
        }
    });
    let order = |visual: &mut gpui::VisualTestContext| {
        view.read_with(visual, |view, _| {
            view.model
                .selection
                .as_ref()
                .unwrap()
                .files
                .iter()
                .map(|file| file.path.clone())
                .collect::<Vec<_>>()
        })
    };
    visual.simulate_keystrokes("]");
    visual.run_until_parked_with_frame();
    assert_eq!(
        order(&mut visual),
        ["/fixture/b.png", "/fixture/a.png", "/fixture/c.png"]
    );
    visual.simulate_keystrokes("[");
    visual.run_until_parked();
    assert_eq!(
        order(&mut visual),
        ["/fixture/a.png", "/fixture/b.png", "/fixture/c.png"]
    );
    // Deliver the key before a new paint can restore the missing mark.
    visual.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.preview.borrow_mut().marked = None;
            view.key(
                &gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("]").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
        });
    });
    assert_eq!(
        order(&mut visual),
        ["/fixture/a.png", "/fixture/b.png", "/fixture/c.png"]
    );
}

#[gpui::test]
fn convert_space_and_arrows_stay_on_the_active_control(cx: &mut TestAppContext) {
    let (view, mut visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let p =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 0.),
            cx,
        )
    });
    view.update_in(&mut visual, |view, window, cx| {
        assert!(view.open(
            Action::Convert,
            selected(Kind::Image, &["a.png"]),
            window,
            cx
        ));
    });
    visual.run_until_parked();
    let read = |visual: &mut gpui::VisualTestContext| {
        view.read_with(visual, |view, _| {
            let Some(Card::Convert(c)) = &view.model.card else {
                panic!("expected Convert");
            };
            (c.cursor, c.strip)
        })
    };
    let initial = read(&mut visual);
    visual.simulate_keystrokes("space");
    assert_eq!(read(&mut visual), initial);
    visual.simulate_keystrokes("down");
    let selected = read(&mut visual);
    assert_ne!(selected.0, initial.0);
    assert_eq!(selected.1, initial.1);
    for stop in [Focus::Check, Focus::Cancel, Focus::Submit] {
        view.update_in(&mut visual, |view, _, _| view.model.focus = Some(stop));
        visual.simulate_keystrokes("up down");
        assert_eq!(read(&mut visual), selected, "{stop:?}");
    }
    view.update_in(&mut visual, |view, _, _| {
        view.model.focus = Some(Focus::Check)
    });
    visual.simulate_keystrokes("space");
    assert_eq!(read(&mut visual), (selected.0, !selected.1));
}

#[test]
fn output_focus_skips_unavailable_submit_and_recovers_on_failure() {
    let catalog = crate::test_catalogs::english();
    for (action, kind, files, recovery) in [
        (
            Action::Combine,
            Kind::Image,
            &["a.png", "b.png"][..],
            Focus::Preview,
        ),
        (
            Action::Convert,
            Kind::Office,
            &["a.docx"][..],
            Focus::Cancel,
        ),
    ] {
        let mut model = super::tests::draft(action, kind, files);
        let opening = if action == Action::Combine {
            Focus::Name
        } else {
            Focus::Cancel
        };
        assert_eq!(model.focus, Some(opening));
        assert!(!model.focus_order().contains(&Focus::Submit));
        super::tests::checked(&mut model);
        assert_eq!(model.focus, Some(Focus::Submit));
        model.submit(&catalog);
        let request = model.run.as_ref().unwrap().ticket.request;
        assert!(model.line(
            &format!(r#"{{"t":"error","requestId":{request},"msg":"disk full"}}"#),
            &catalog
        ));
        assert_eq!(model.focus, Some(recovery));
    }
    let print = super::tests::draft(Action::Print, Kind::Pdf, &["a.pdf"]);
    assert_eq!(print.focus_order(), [Focus::Cancel]);
    assert_eq!(print.focus, Some(Focus::Cancel));
}

fn verify_enter(
    cx: &mut TestAppContext,
    action: Action,
    kind: Kind,
    paths: &[&str],
    pending: Focus,
    ready: Focus,
    submits: &[Focus],
) {
    let catalog = crate::test_catalogs::english();
    let draft = || {
        let mut model = super::tests::draft(action, kind, paths);
        assert_eq!(model.focus, Some(pending));
        if action == Action::Combine {
            model.setting(Focus::Layout, 2, &catalog);
        }
        if let Some(Card::Print(p)) = &model.card {
            let id = p.pending.unwrap().request;
            assert!(model.line(
                &format!(r#"{{"t":"printoptions","id":{id},"ok":true,"destinations":[{{"name":"Lab","default":true}}],"printer":"Lab","duplex":true,"twoSided":false,"color":true,"grayscale":false}}"#),
                &catalog
            ));
        } else if kind == Kind::Pdf && action == Action::Convert {
            let Some(Card::Convert(c)) = &model.card else {
                unreachable!()
            };
            model.document_pages(c.count_pending.unwrap(), Ok(3), &catalog);
            super::tests::checked(&mut model);
        } else {
            super::tests::checked(&mut model);
        }
        assert!(model.can_submit());
        assert_eq!(model.focus, Some(ready));
        model.effects.clear();
        model
    };
    let (view, mut visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let p =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(catalog.clone()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 0.),
            cx,
        )
    });
    for stop in draft().focus_order() {
        view.update_in(&mut visual, |view, window, cx| {
            view.printer_menu.close();
            view.editor.close();
            view.model = draft();
            view.model.focus = Some(stop);
            window.focus(&view.focus, cx);
            view.flush(cx);
        });
        visual.run_until_parked();
        visual.simulate_keystrokes("enter");
        view.read_with(&visual, |view, _| {
            assert_eq!(
                view.model.busy,
                submits.contains(&stop),
                "{action:?} {stop:?}"
            );
            assert_eq!(
                view.model.card.is_none(),
                stop == Focus::Cancel,
                "{action:?} {stop:?}"
            );
            if matches!(stop, Focus::Duplex | Focus::Grayscale) {
                let Some(Card::Print(print)) = &view.model.card else {
                    unreachable!()
                };
                assert_eq!(print.two_sided, stop == Focus::Duplex);
                assert_eq!(print.grayscale, stop == Focus::Grayscale);
            }
        });
    }
}

#[gpui::test]
fn combine_opens_ready_and_enter_submits_from_text_and_submit(cx: &mut TestAppContext) {
    verify_enter(
        cx,
        Action::Combine,
        Kind::Image,
        &["a.png", "b.png"],
        Focus::Name,
        Focus::Submit,
        &[Focus::Name, Focus::Columns, Focus::Submit],
    );
}

#[gpui::test]
fn convert_opens_on_formats_and_enter_respects_each_stop(cx: &mut TestAppContext) {
    verify_enter(
        cx,
        Action::Convert,
        Kind::Image,
        &["a.png"],
        Focus::Formats,
        Focus::Formats,
        &[Focus::Formats, Focus::Submit],
    );
    verify_enter(
        cx,
        Action::Convert,
        Kind::Pdf,
        &["a.pdf"],
        Focus::Formats,
        Focus::Formats,
        &[Focus::Formats, Focus::Pages, Focus::Submit],
    );
}

#[gpui::test]
fn print_opens_on_submit_when_ready_and_enter_toggles_the_checks(cx: &mut TestAppContext) {
    verify_enter(
        cx,
        Action::Print,
        Kind::Pdf,
        &["a.pdf"],
        Focus::Cancel,
        Focus::Submit,
        &[Focus::Copies, Focus::Pages, Focus::Submit],
    );
}

#[gpui::test]
fn busy_cancel_uses_one_request_for_escape_enter_and_space(cx: &mut TestAppContext) {
    use super::{host::OutputEvent, seam::Effect};
    let (view, mut visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let p =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 0.),
            cx,
        )
    });
    let sends = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let _subscription = visual.update(|_, cx| {
        let sends = sends.clone();
        cx.subscribe(&view, move |_, OutputEvent(effect), _| {
            if let Effect::Send(line) = effect {
                sends.borrow_mut().push(line.clone());
            }
        })
    });
    for action in [Action::Combine, Action::Convert] {
        for key in ["escape", "enter", "space"] {
            for operation in [None, Some(73)] {
                view.update_in(&mut visual, |view, window, cx| {
                    view.model = super::tests::draft(action, Kind::Image, &["a.png", "b.png"]);
                    super::tests::checked(&mut view.model);
                    view.model.submit(&view.catalog);
                    view.model.run.as_mut().unwrap().operation = operation;
                    view.model.effects.clear();
                    view.flush(cx);
                    assert_eq!(view.model.focus, Some(Focus::Cancel));
                    window.focus(&view.focus, cx);
                });
                sends.borrow_mut().clear();
                visual.simulate_keystrokes(&format!("{key} {key}"));
                view.read_with(&visual, |view, _| {
                    assert!(view.model.run.as_ref().unwrap().cancel_requested)
                });
                let expected: Vec<_> = operation.into_iter().map(super::wire::cancel).collect();
                assert_eq!(*sends.borrow(), expected, "{action:?} {key} {operation:?}");
            }
        }
    }
}

#[gpui::test]
fn dense_combine_uses_numbered_filenames_and_requires_a_visible_neighbor(cx: &mut TestAppContext) {
    let (view, mut visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let p =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 0.),
            cx,
        )
    });
    visual.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(800.)));
    let names: Vec<_> = (0..32).map(|at| format!("image-{at:02}.png")).collect();
    let refs: Vec<_> = names.iter().map(String::as_str).collect();
    view.update_in(&mut visual, |view, window, cx| {
        assert!(view.open(Action::Combine, selected(Kind::Image, &refs), window, cx));
        let image = Arc::new(crate::image_frame::still(
            image::RgbaImage::from_raw(1, 1, vec![255; 4]).unwrap(),
        ));
        view.set_thumbnails(
            11,
            names
                .iter()
                .map(|name| super::seam::Thumbnail {
                    path: format!("/fixture/{name}"),
                    size: (100, 100),
                    image: image.clone(),
                })
                .collect(),
            cx,
        );
        view.model.opening_focus = false;
        view.model.setting(Focus::Layout, 0, &view.catalog);
        view.model.focus = Some(Focus::Preview);
        view.flush(cx);
    });
    visual.run_until_parked_with_frame();
    view.read_with(&visual, |view, _| {
        let geometry = view.preview.borrow();
        assert!(!geometry.thumbnails);
        assert!(geometry.can_reorder(0, 1));
    });
    view.update_in(&mut visual, |view, _, _| {
        let mut geometry = view.preview.borrow_mut();
        geometry.items.retain(|(index, _)| *index != 1);
        assert!(!geometry.can_reorder(0, 1));
    });
}
