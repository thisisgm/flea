use super::*;

#[gpui::test]
fn compact_protocols_and_fields_keep_whole_pixel_insets(cx: &mut TestAppContext) {
    use crate::list::Typeface;

    let (_root, catalog) = input_tests::catalog();
    let (card, cx) =
        cx.add_window_view(|_, cx| NetworkView::new(catalog, input_tests::palette(), cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.update(|window, cx| {
        cx.set_global(Typeface::omarchy_default().at_base(12));
        cx.set_reduce_motion(true);
        card.update(cx, |view, cx| view.open(window, cx));
        window.refresh();
        window.draw(cx).clear(cx);
        let view = card.read(cx);
        let drawn = view.drawn.borrow();
        let well = drawn
            .boxes
            .iter()
            .find(|paint| paint.fill == view.palette.controls.segments.well)
            .unwrap()
            .rect;
        assert_eq!((well.w, well.h), (398., 24.));
        let options: Vec<_> = drawn
            .boxes
            .iter()
            .filter(|paint| paint.rect.y == well.y + 3.)
            .collect();
        assert_eq!(options.len(), 5);
        assert_eq!(options[0].rect.x, well.x + 3.);
        let last = options.last().unwrap().rect;
        assert_eq!(last.x + last.w + 3., well.x + well.w);
        for option in &options {
            assert_eq!(option.rect.y + option.rect.h + 3., well.y + well.h);
        }
        for focus in [
            Focus::Label,
            Focus::Host,
            Focus::Port,
            Focus::Path,
            Focus::Domain,
            Focus::User,
            Focus::Password,
        ] {
            let (_, field) = drawn.hits.iter().find(|(hit, _)| *hit == focus).unwrap();
            assert_eq!(field.h, 26., "{focus:?}");
        }
        let (_, button) = drawn
            .hits
            .iter()
            .find(|(hit, _)| *hit == Focus::Connect)
            .unwrap();
        assert_eq!(drawn.card.unwrap().h - button.y - button.h, well.x);
    });
}

#[gpui::test]
fn compact_hit_floor_network_tls_and_dialog_buttons(cx: &mut TestAppContext) {
    let (_root, catalog) = input_tests::catalog();
    let (card, cx) =
        cx.add_window_view(|_, cx| NetworkView::new(catalog, input_tests::palette(), cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    for body in [9, 10, 12] {
        cx.update(|window, cx| {
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(body));
            card.update(cx, |view, cx| {
                view.open(window, cx);
                view.model.pick(3);
                view.changed(cx);
            });
            window.refresh();
            window.draw(cx).clear(cx);
            let view = card.read(cx);
            assert_eq!(view.scale, body as f32 / 14.);
            let drawn = view.drawn.borrow();
            let frame = drawn.card.unwrap().bounds();
            for focus in [Focus::Tls, Focus::Cancel, Focus::Connect] {
                let (_, rect) = drawn.hits.iter().find(|(hit, _)| *hit == focus).unwrap();
                let target = rect.bounds().intersect(&frame);
                let floor = px(crate::controls::HIT_MIN);
                assert!(
                    target.size.width >= floor && target.size.height >= floor,
                    "{body} {focus:?}: {target:?}"
                );
            }
        });
    }
}

#[gpui::test]
fn connecting_network_cancel_holds_focus_and_accepts_keyboard(cx: &mut TestAppContext) {
    let (_root, catalog) = input_tests::catalog();
    let (card, cx) =
        cx.add_window_view(|_, cx| NetworkView::new(catalog, input_tests::palette(), cx));
    for key in ["enter", "space", "escape"] {
        cx.update(|window, cx| {
            card.update(cx, |view, cx| {
                view.open(window, cx);
                view.model.form.host = "lab.example".into();
                view.model.form.path = "/share".into();
                let effects = view.model.submit();
                assert!(view.model.connecting);
                assert_eq!(view.model.focus, Focus::Cancel);
                view.effects(effects, cx);
            })
        });
        cx.simulate_keystrokes("tab");
        assert_eq!(
            card.read_with(cx, |view, _| view.model.focus),
            Focus::Cancel
        );
        cx.simulate_keystrokes(key);
        assert!(!card.read_with(cx, |view, _| view.model.opened), "{key}");
    }
}

#[gpui::test]
fn compact_hit_floor_network_protocol_cells(cx: &mut TestAppContext) {
    let (_root, catalog) = input_tests::catalog();
    let (card, visual) =
        cx.add_window_view(|_, cx| NetworkView::new(catalog, input_tests::palette(), cx));
    visual.simulate_resize(size(px(1280.), px(800.)));
    for body in [9, 10, 12, 14] {
        let points = visual.update(|window, cx| {
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(body));
            cx.set_reduce_motion(true);
            card.update(cx, |view, cx| view.open(window, cx));
            window.refresh();
            window.draw(cx).clear(cx);
            let view = card.read(cx);
            let drawn = view.drawn.borrow();
            let origin = gpui::point(px(drawn.origin.0), px(drawn.origin.1));
            let hits: Vec<_> = drawn
                .hits
                .iter()
                .filter(|(focus, _)| matches!(focus, Focus::Protocol(_)))
                .map(|(_, hit)| hit.bounds() + origin)
                .collect();
            assert_eq!(hits.len(), view.words.protocols.len());
            let metrics = crate::controls::SegmentMetrics::scaled(view.scale);
            crate::controls::segment_hit_points(&hits, metrics.thumb_h)
        });
        for (i, point) in points.into_iter().enumerate() {
            visual.simulate_click(point, gpui::Modifiers::none());
            assert_eq!(
                card.read_with(visual, |view, _| view.model.form.protocol as usize),
                i
            );
        }
    }
}

#[gpui::test]
fn reselecting_network_protocol_preserves_the_custom_port(cx: &mut TestAppContext) {
    let (_root, catalog) = input_tests::catalog();
    let (card, cx) =
        cx.add_window_view(|_, cx| NetworkView::new(catalog, input_tests::palette(), cx));
    cx.simulate_resize(size(px(850.), px(770.)));
    cx.update(|window, cx| {
        card.update(cx, |view, cx| {
            view.open(window, cx);
            view.model.form.host = "nas.local".into();
            view.model.form.path = "share".into();
        });
    });
    let target = |window: &mut gpui::Window, app: &mut gpui::App, focus| {
        window.refresh();
        window.draw(app).clear(app);
        let drawn = card.read(app).drawn.borrow();
        let hit = drawn.hits.iter().find(|(key, _)| *key == focus).unwrap().1;
        gpui::point(
            px(drawn.origin.0 + hit.x + hit.w / 2.),
            px(drawn.origin.1 + hit.y + hit.h / 2.),
        )
    };
    let sftp = Focus::Protocol(1);
    let click_sftp = cx.update(|window, app| target(window, app, sftp));
    cx.simulate_click(click_sftp, gpui::Modifiers::none());
    let click_port = cx.update(|window, app| target(window, app, Focus::Port));
    cx.simulate_click(click_port, gpui::Modifiers::none());
    cx.simulate_keystrokes("ctrl-a 2 2 2 2 shift-left shift-left");
    let check_form = |view: &NetworkView| {
        assert_eq!(view.model.form.port, "2222");
        assert_eq!(
            view.model.form.uri().as_deref(),
            Some("sftp://nas.local:2222/share")
        );
    };
    let check_port = |view: &NetworkView, _app: &gpui::App| {
        check_form(view);
        assert_eq!(view.model.focus, Focus::Port);
        assert_eq!(view.input.text, "2222");
        assert_eq!(view.input.selected, 2..4);
    };
    cx.simulate_click(click_sftp, gpui::Modifiers::none());
    card.read_with(cx, check_port);
    cx.update(|_, app| {
        card.update(app, |view, cx| view.accessible_activate(sftp, cx));
    });
    card.read_with(cx, check_port);

    cx.simulate_keystrokes("shift-tab shift-tab shift-tab");
    for key in ["space", "enter"] {
        cx.simulate_keystrokes(key);
        card.read_with(cx, |view, _| {
            check_form(view);
            assert_eq!(view.model.focus, sftp);
        });
    }
    cx.simulate_keystrokes("tab tab tab");
    card.read_with(cx, |view, _| assert_eq!(view.input.text, "2222"));

    let click_smb = cx.update(|window, app| target(window, app, Focus::Protocol(0)));
    cx.simulate_click(click_smb, gpui::Modifiers::none());
    card.read_with(cx, |view, _| {
        assert_eq!(view.model.form.port, "445");
        assert_eq!(view.input.text, "445");
        assert_eq!(
            view.model.form.uri().as_deref(),
            Some("smb://nas.local/share")
        );
    });
}

#[gpui::test]
fn clipped_network_eye_is_inert_until_scrolled_into_view(cx: &mut TestAppContext) {
    use gpui::{point, Modifiers, MouseButton, ScrollDelta, ScrollEvent};

    let (_root, catalog) = input_tests::catalog();
    let (card, cx) =
        cx.add_window_view(|_, cx| NetworkView::new(catalog, input_tests::palette(), cx));
    cx.simulate_resize(size(px(900.), px(740.)));
    cx.update(|window, cx| {
        cx.set_global(crate::list::Typeface::omarchy_default().at_base(20));
        card.update(cx, |view, cx| view.open(window, cx));
        window.draw(cx).clear(cx);
    });
    let strip = card.read_with(cx, |view, _| {
        assert_eq!(view.scroll, 0.);
        let drawn = view.drawn.borrow();
        let field = view
            .field_rect(Focus::Password, drawn.card.unwrap().w)
            .unwrap();
        let eye = crate::g2::network_shares::marks::eye_rect(field, view.scale);
        let clip = drawn.body().unwrap();
        let visible = (clip.y + clip.h) - eye.y;
        assert!(
            visible > 0. && visible < crate::controls::HIT_MIN,
            "{visible}"
        );
        assert!(!drawn.hits.iter().any(|(focus, _)| *focus == Focus::Eye));
        point(
            px(drawn.origin.0 + eye.x + eye.w / 2.),
            px(drawn.origin.1 + eye.y + visible / 2.),
        )
    });
    cx.simulate_mouse_down(strip, MouseButton::Left, Modifiers::none());
    assert!(!card.read_with(cx, |view, _| view.model.reveal));
    cx.simulate_mouse_up(strip, MouseButton::Left, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position: strip,
        delta: ScrollDelta::Lines(point(0., -2.)),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let eye = card.read_with(cx, |view, _| {
        let drawn = view.drawn.borrow();
        let hit = drawn
            .hits
            .iter()
            .find(|(focus, _)| *focus == Focus::Eye)
            .unwrap()
            .1;
        let field = view
            .field_rect(Focus::Password, drawn.card.unwrap().w)
            .unwrap();
        assert_eq!(
            hit.h,
            crate::g2::network_shares::marks::eye_rect(field, view.scale).h
        );
        point(
            px(drawn.origin.0 + hit.x + hit.w / 2.),
            px(drawn.origin.1 + hit.y + hit.h / 2.),
        )
    });
    cx.simulate_mouse_down(eye, MouseButton::Left, Modifiers::none());
    assert!(card.read_with(cx, |view, _| view.model.reveal));
    cx.simulate_mouse_up(eye, MouseButton::Left, Modifiers::none());
    assert!(!card.read_with(cx, |view, _| view.model.reveal));
}

#[gpui::test]
fn compact_hit_floor_network_fields_are_disjoint(cx: &mut TestAppContext) {
    let (_root, catalog) = input_tests::catalog();
    let (card, cx) =
        cx.add_window_view(|_, cx| NetworkView::new(catalog, input_tests::palette(), cx));
    cx.simulate_resize(size(px(900.), px(740.)));
    for body in [9, 10] {
        cx.update(|window, cx| {
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(body));
            card.update(cx, |view, cx| view.open(window, cx));
            window.refresh();
            window.draw(cx).clear(cx);
        });
        card.read_with(cx, |view, _| {
            let drawn = view.drawn.borrow();
            for (focus, field) in &drawn.fields {
                let hit = drawn.hits.iter().find(|(key, _)| key == focus).unwrap().1;
                if *focus != Focus::Password {
                    assert!(field.h < crate::controls::HIT_MIN, "{body} {focus:?}");
                }
                assert!(hit.has_pointer_room(), "{body} {focus:?} {hit:?}");
                for (other, rect) in drawn.hits.iter().filter(|(key, _)| key != focus) {
                    let overlap = hit.bounds().intersect(&rect.bounds());
                    assert!(
                        overlap.size.width <= px(0.) || overlap.size.height <= px(0.),
                        "{body} {focus:?} overlaps {other:?}"
                    );
                }
            }
            assert_eq!(drawn.fields.len(), 7);
        });
    }
}
