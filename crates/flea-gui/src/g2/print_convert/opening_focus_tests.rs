use super::{
    controls::Control,
    host::OutputView,
    model::{Action, Card, Focus},
    tests::selected,
};
use flea::ui_logic_print_convert::output::{Kind, COMBINE_FORMATS};
use gpui::{px, size, TestAppContext};
use std::sync::Arc;

#[gpui::test]
fn delayed_print_keeps_opening_focus_after_ignored_keys(cx: &mut TestAppContext) {
    use super::{host::OutputEvent, seam::Effect};
    let (view, mut visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let palette =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&palette, 0.),
            cx,
        )
    });
    let submits = std::rc::Rc::new(std::cell::Cell::new(0));
    let _subscription = visual.update(|_, cx| {
        let submits = submits.clone();
        cx.subscribe(&view, move |_, OutputEvent(effect), _| {
            if matches!(effect, Effect::Send(line) if line.contains(r#""c":"print""#)) {
                submits.set(submits.get() + 1);
            }
        })
    });
    for (key, ready) in [("left", Focus::Submit), ("tab", Focus::Cancel)] {
        let query = view.update_in(&mut visual, |view, window, cx| {
            assert!(view.open(Action::Print, selected(Kind::Pdf, &["a.pdf"]), window, cx));
            assert_eq!(view.model.focus, Some(Focus::Cancel));
            let Some(Card::Print(print)) = &view.model.card else {
                unreachable!()
            };
            print.pending.unwrap().request
        });
        visual.run_until_parked();
        visual.simulate_keystrokes(key);
        view.update_in(&mut visual, |view, _, cx| {
            assert!(view.line(
                &format!(r#"{{"t":"printoptions","id":{query},"ok":true,"destinations":[{{"name":"Lab","default":true}}],"printer":"Lab","duplex":true,"twoSided":false,"color":true,"grayscale":false}}"#),
                cx,
            ));
            assert_eq!(view.model.focus, Some(ready));
        });
        visual.simulate_keystrokes("enter");
        assert_eq!(submits.get(), 1, "{key}");
        view.update_in(&mut visual, |view, _, cx| {
            view.model.busy = false;
            view.model.run = None;
            view.model.close();
            view.flush(cx);
        });
    }
}

#[gpui::test]
fn combine_collision_edit_retains_name_focus_and_caret(cx: &mut TestAppContext) {
    use flea::ui_logic_print_convert::output::combined_name;
    let root = crate::presentation::fixture::Fixture::new("combine-collision");
    let mut selection = selected(Kind::Image, &["a.png", "b.png"]);
    for source in &mut selection.files {
        let path = root.path().join(source.path.rsplit('/').next().unwrap());
        std::fs::write(&path, []).unwrap();
        source.path = path.to_str().unwrap().to_owned();
    }
    let original = combined_name(std::path::Path::new(&selection.files[0].path), "png");
    std::fs::write(root.path().join(&original), []).unwrap();

    let (view, mut visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let palette =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&palette, 0.),
            cx,
        )
    });
    let status = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let _subscription = visual.update(|_, cx| {
        let status = status.clone();
        cx.subscribe(&view, move |_, super::host::OutputEvent(effect), _| {
            if let super::seam::Effect::Status { text, .. } = effect {
                status.borrow_mut().push(text.clone());
            }
        })
    });
    visual.simulate_resize(size(px(820.), px(720.)));
    view.update_in(&mut visual, |view, window, cx| {
        assert!(view.open(Action::Combine, selection, window, cx));
    });
    let draw = |visual: &mut gpui::VisualTestContext| {
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.refresh();
            window.draw(cx);
        });
    };
    draw(&mut visual);
    view.read_with(&visual, |view, _| {
        assert!(matches!(&view.model.card, Some(Card::Combine(c)) if c.collision));
        assert_eq!(view.model.focus, Some(Focus::Name));
        assert!(!view.model.can_submit());
        assert_eq!(
            view.model.error,
            view.catalog
                .tr_args("dialogs.output.error.exists", &[&original]),
        );
    });
    let name = visual.debug_bounds("op4-control-Field(Name)").unwrap();
    let error = visual.debug_bounds("op4-name-error").unwrap();
    let body = visual.debug_bounds("op4-body").unwrap();
    assert!(error.top() >= name.bottom() && error.bottom() <= body.bottom());
    visual.simulate_resize(size(px(500.), px(850.)));
    visual.update(|_, cx| cx.set_global(crate::list::Typeface::omarchy_default().at_base(20)));
    draw(&mut visual);
    let short_error = visual.debug_bounds("op4-name-error").unwrap();
    let long = format!("{}.png", "x".repeat(236));
    view.update_in(&mut visual, |view, window, cx| {
        let Some(Card::Combine(combine)) = &mut view.model.card else {
            panic!("Combine must remain open");
        };
        combine.name = long.clone();
        let caption = super::collision::collision_caption(
            view,
            &long,
            f32::from(short_error.size.width),
            window,
        );
        assert!(caption.contains("already exists"));
        assert!(caption.contains("\u{2026}"));
        assert!(!caption.contains('\n'));
        assert_eq!(view.scale.body, 20.);
        cx.notify();
    });
    draw(&mut visual);
    let error = visual.debug_bounds("op4-name-error").unwrap();
    assert_eq!(
        error, short_error,
        "a long filename fits the same reserved line"
    );
    view.update_in(&mut visual, |view, _, cx| {
        if let Some(Card::Combine(combine)) = &mut view.model.card {
            combine.name = original.clone();
        }
        cx.set_global(crate::list::Typeface::omarchy_default());
    });
    visual.simulate_resize(size(px(820.), px(720.)));
    visual.simulate_keystrokes("home");
    visual.simulate_input("x");
    draw(&mut visual);
    view.read_with(&visual, |view, _| {
        assert!(view.model.can_submit());
        assert!(view.model.error.is_empty());
        assert_eq!(view.model.focus, Some(Focus::Name));
        assert_eq!(view.editor.entry.cursor(), 1);
    });
    visual.simulate_input("y");
    draw(&mut visual);
    view.read_with(&visual, |view, _| {
        assert_eq!(view.model.focus, Some(Focus::Name));
        assert_eq!(view.editor.entry.cursor(), 2);
        assert_eq!(view.editor.entry.text, format!("xy{original}"));
    });
    assert!(visual.debug_bounds("op4-name-error").is_none());
    visual.simulate_keystrokes("escape");
    draw(&mut visual);
    assert!(view.read_with(&visual, |view, _| view.model.card.is_none()));
    assert!(status.borrow().is_empty());
    root.cleanup();
}

#[gpui::test]
fn compact_hit_floor_combine_layout_and_format(cx: &mut TestAppContext) {
    let (output, mut visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let palette = crate::g2::file_ops::palette::CardPalette::from_theme(
            &window.text_style(),
            Default::default(),
            0.,
        );
        OutputView::new(Arc::new(crate::test_catalogs::english()), palette, cx)
    });
    visual.simulate_resize(size(px(1280.), px(800.)));
    for body in [9, 10, 12, 14] {
        output.update_in(&mut visual, |view, window, cx| {
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(body));
            view.model.close();
            view.open(
                Action::Combine,
                selected(Kind::Image, &["a.png", "b.png"]),
                window,
                cx,
            );
        });
        for (focus, count) in [(Focus::Layout, 3), (Focus::Format, COMBINE_FORMATS.len())] {
            visual.update(|window, cx| {
                window.refresh();
                window.draw(cx);
            });
            if body < 12 {
                use crate::controls::SegmentedTrack;
                let metrics = output.read_with(&visual, |view, _| view.scale.segments());
                let field = visual.debug_bounds("op4-control-Field(Columns)").unwrap();
                for selector in ["op4-well-Layout", "op4-well-Format"] {
                    let well = visual.debug_bounds(selector).unwrap();
                    let offset = px(SegmentedTrack::well_offset(metrics));
                    assert_eq!(
                        (field.top(), field.bottom()),
                        (well.top() + offset, well.bottom() - offset)
                    );
                }
            }
            let points = output.read_with(&visual, |view, _| {
                let probe = &view.observed.probe;
                let hits: Vec<_> = (0..count)
                    .map(|i| {
                        let id = format!("control:{}", Control::Choice(focus, i).code());
                        probe.clipped(&id).unwrap()
                    })
                    .collect();
                crate::controls::segment_hit_points(&hits, view.scale.segments().thumb_h)
            });
            for (i, point) in points.into_iter().enumerate() {
                visual.simulate_click(point, gpui::Modifiers::none());
                output.read_with(&visual, |view, _| {
                    let Some(Card::Combine(combine)) = &view.model.card else {
                        panic!("Combine closed");
                    };
                    if focus == Focus::Layout {
                        assert_eq!(combine.settings.layout as usize, i);
                    } else {
                        assert_eq!(combine.format, COMBINE_FORMATS[i]);
                    }
                });
            }
        }
    }
}

#[gpui::test]
fn delayed_office_convert_keeps_opening_focus_after_ignored_keys(cx: &mut TestAppContext) {
    let (view, mut visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let palette = crate::g2::file_ops::palette::CardPalette::from_theme(
            &window.text_style(),
            Default::default(),
            0.,
        );
        OutputView::new(Arc::new(crate::test_catalogs::english()), palette, cx)
    });
    view.update_in(&mut visual, |view, window, cx| {
        assert!(view.model.open(
            Action::Convert,
            selected(Kind::Office, &["a.docx"]),
            &view.catalog
        ));
        assert_eq!(view.model.focus, Some(Focus::Cancel));
        // Hold the existence check pending until the real keystrokes have reached the card.
        view.model.effects.clear();
        window.focus(&view.focus, cx);
        view.flush(cx);
    });
    visual.simulate_keystrokes("left up");
    view.update_in(&mut visual, |view, _, cx| {
        assert_eq!(view.model.focus, Some(Focus::Cancel));
        super::tests::checked(&mut view.model);
        view.flush(cx);
        assert_eq!(view.model.focus, Some(Focus::Submit));
    });
}

#[gpui::test]
fn combine_arabic_name_keeps_its_origin_and_masks_editor_focus(cx: &mut TestAppContext) {
    let (output, mut visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        window.set_layout_mirrored(true);
        let palette = crate::g2::file_ops::palette::CardPalette::from_theme(
            &window.text_style(),
            Default::default(),
            0.,
        );
        OutputView::new(crate::row::fit_tests::catalog("ar"), palette, cx)
    });
    visual.simulate_resize(size(px(820.), px(720.)));
    for body in [14, 20] {
        output.update_in(&mut visual, |view, window, cx| {
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(body));
            view.model.close();
            assert!(view.open(
                Action::Combine,
                selected(Kind::Image, &["a.png", "b.png"]),
                window,
                cx
            ));
        });
        crate::presentation::frame_gate::capture(&mut visual);
        let name = "op4-control-Field(Name)";
        let text = "op4-static-value-Name";
        let window_width = visual.update(|window, _| window.viewport_size().width);
        let resting_origin = |visual: &mut gpui::VisualTestContext| {
            let bounds = visual.debug_bounds(text).unwrap();
            (window_width - bounds.left(), bounds.top())
        };
        let (text_right, text_top) = resting_origin(&mut visual);
        let at = visual.debug_bounds(name).unwrap().center();
        visual.simulate_click(at, gpui::Modifiers::none());
        visual.simulate_keystrokes("home shift-end");
        for selection in [true, false] {
            if !selection {
                visual.simulate_keystrokes("end");
            }
            for active in [true, false, true] {
                if active {
                    visual.update(|window, _| window.activate_window());
                } else {
                    visual.deactivate_window();
                }
                let (scale, quads) = crate::presentation::frame_gate::capture(&mut visual);
                let bounds = visual.debug_bounds(name).unwrap().scale(scale);
                assert!(
                    crate::presentation::frame_gate::button_borders(bounds, &quads, scale)
                        .any(|quad| quad.border_widths.top.0
                            == if active { 2. * scale } else { scale })
                );
                output.read_with(&visual, |view, _| {
                    assert_eq!(view.model.focus, Some(Focus::Name));
                    let draw = view.editor.drawn.borrow();
                    let paint = draw.paint.as_ref().unwrap();
                    let advance = draw.line.run.as_ref().unwrap().line().width;
                    let rest_origin = text_right - advance;
                    let mirrored_left = window_width - paint.bounds.right();
                    let edit_origin = mirrored_left + (paint.origin - paint.bounds.left());
                    assert_eq!(
                        (
                            edit_origin.round() - rest_origin.round(),
                            paint.text_top.round() - text_top.round()
                        ),
                        (px(0.), px(0.)),
                        "body {body}",
                    );
                    assert_eq!(paint.text, "a (combined).png");
                    assert_eq!(paint.selection.is_some(), active && selection);
                    assert_eq!(paint.caret.is_some(), active && !selection);
                    if let Some(caret) = paint.caret {
                        assert_eq!(
                            caret.intersect(&paint.mask),
                            caret,
                            "whole caret remains visible"
                        );
                    }
                });
            }
        }
        visual.simulate_keystrokes("tab");
        crate::presentation::frame_gate::capture(&mut visual);
        assert_eq!(resting_origin(&mut visual), (text_right, text_top));
    }
}
