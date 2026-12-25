//! Keyboard focus, painted controls and the AccessKit tree of the live Network Shares card.
use super::{dialog::Focus, input_tests, view::NetworkView};
use flea::ui_logic_network_shares::form::Protocol;
use gpui::{accesskit::Node, px, size, App, Element, Entity, Role, TestAppContext, Window};

fn control(
    card: &Entity<NetworkView>,
    window: &mut Window,
    cx: &mut App,
    focus: Focus,
    label: &str,
    role: Role,
) -> Node {
    let node = card.update(cx, |view, cx| {
        let at = view
            .model
            .accessible_stops()
            .position(|stop| stop == focus)
            .unwrap();
        let controls = view.accessible_controls(window, cx);
        let element = &controls[at];
        assert_eq!(element.a11y_role(), Some(role));
        let mut node = Node::new(role);
        element.write_a11y_info(&mut node);
        assert_eq!(node.label(), Some(label));
        node
    });
    window.refresh();
    window.draw(cx).clear(cx);
    node
}

#[gpui::test]
fn protocol_track_has_one_tab_stop_and_arrows_move_the_visible_thumb(cx: &mut TestAppContext) {
    let (_root, catalog) = input_tests::catalog();
    let (card, cx) =
        cx.add_window_view(|_, cx| NetworkView::new(catalog, input_tests::palette(), cx));
    cx.simulate_resize(size(px(850.), px(770.)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        card.update(cx, |v, cx| {
            v.open(window, cx);
        });
        let label = card.read(cx).words.fields[1].clone();
        control(&card, window, cx, Focus::Host, &label, Role::TextInput);
        let view = card.read(cx);
        let drawn = view.drawn.borrow();
        let rect = drawn
            .hits
            .iter()
            .find(|(f, _)| *f == Focus::Host)
            .unwrap()
            .1;
        let host = drawn.boxes.iter().find(|b| b.rect == rect).unwrap();
        assert_eq!(host.border, view.palette.controls.focus);
        assert_eq!(host.edge, None);
        assert!(!host.square_leading);
        assert_eq!(host.border_width, 2.);
    });
    let mut previous_x = 0.;
    for (key, index, mirrored) in [
        ("shift-tab shift-tab", 0, false),
        ("left", 4, false),
        ("left", 3, false),
        ("right", 4, false),
        ("right", 3, true),
        ("left", 4, true),
    ] {
        cx.update(|window, _| window.set_layout_mirrored(mirrored));
        cx.simulate_keystrokes(key);
        cx.update(|window, cx| {
            let label = card.read(cx).words.protocols[index].clone();
            let node = control(
                &card,
                window,
                cx,
                Focus::Protocol(index),
                &label,
                Role::Button,
            );
            assert_eq!(node.is_selected(), Some(true));
            let v = card.read(cx);
            assert_eq!(v.model.form.protocol as usize, index);
            assert_eq!(v.model.focus, Focus::Protocol(index));
            let d = v.drawn.borrow();
            let colors = v.palette.controls;
            let well = d
                .boxes
                .iter()
                .find(|b| b.fill == colors.segments.well)
                .unwrap();
            assert!(!well.square_leading && well.edge.is_none());
            let hit = |focus| d.hits.iter().find(|(f, _)| *f == focus).unwrap().1;
            let field = hit(Focus::Label);
            assert_eq!((well.rect.x, well.rect.w), (field.x, field.w));
            let first = hit(Focus::Protocol(0));
            for at in 0..5 {
                let segment = hit(Focus::Protocol(at));
                assert!((segment.w - first.w).abs() <= 1.);
                assert_eq!(segment.h, 28.);
            }
            let last = hit(Focus::Protocol(4));
            assert!((last.x + last.w + 3. - field.x - field.w).abs() < 0.001);
            let card = d.card.unwrap();
            let connect = hit(Focus::Connect);
            assert!((connect.x + connect.w - field.x - field.w).abs() < 0.001);
            assert_eq!(card.h - connect.y - connect.h, 17.);
            let mut washes = d.boxes.iter().filter(|paint| paint.edge.is_some());
            let wash = washes.next().expect("focused protocol row");
            assert!(washes.next().is_none());
            assert_eq!(wash.edge, Some(colors.focus));
            assert_eq!(wash.border_width, 0.);
            assert!(wash.square_leading);
            assert!(wash.rect.x < well.rect.x);
            assert!(wash.rect.x + wash.rect.w > well.rect.x + well.rect.w);
            let clip = wash
                .clip
                .expect("protocol wash is clipped to the card body band");
            let visible = super::geometry::intersect(wash.rect, clip);
            assert_eq!(visible, wash.rect);
            let edge = super::drawing::Rect { w: 2., ..wash.rect };
            assert_eq!(super::geometry::intersect(edge, clip), edge);
            let selected = hit(Focus::Protocol(index));
            let thumb = d
                .boxes
                .iter()
                .find(|b| b.fill == colors.segments.thumb)
                .unwrap();
            assert_eq!(thumb.rect.x, selected.x);
            let mirrored_x = f32::from(window.viewport_size().width)
                - d.origin.0
                - thumb.rect.x
                - thumb.rect.w / 2.;
            if mirrored {
                assert_eq!(mirrored_x > previous_x, key == "right");
            }
            previous_x = mirrored_x;
        });
    }
    cx.simulate_keystrokes("space tab");
    cx.update(|_, cx| {
        let v = card.read(cx);
        assert_eq!(v.model.form.protocol, Protocol::Nfs);
        assert_eq!(v.model.focus, Focus::Label);
    });
}

#[gpui::test]
fn tls_owns_a_ring_free_row_and_cancel_and_fields_keep_their_corners(cx: &mut TestAppContext) {
    let (_root, catalog) = input_tests::catalog();
    let (card, cx) =
        cx.add_window_view(|_, cx| NetworkView::new(catalog, input_tests::palette(), cx));
    cx.simulate_resize(size(px(850.), px(770.)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        card.update(cx, |v, cx| {
            v.open(window, cx);
            v.model.form.pick(Protocol::Ftps);
            v.model.form.tls = false;
            v.model.focus = Focus::Tls;
            v.load_input();
            v.changed(cx);
        })
    });
    let long_caption = "Se connecter au partage réseau distant";
    let check = |window: &mut Window, cx: &mut App, focused: Focus, checked| {
        let (label, role) = {
            let v = card.read(cx);
            match focused {
                Focus::Tls => (v.words.tls.clone(), Role::CheckBox),
                Focus::Discover => (v.words.discover.clone(), Role::Button),
                Focus::Cancel => (v.words.cancel.clone(), Role::Button),
                _ => (v.words.connect.clone(), Role::Button),
            }
        };
        let node = control(&card, window, cx, focused, &label, role);
        if focused == Focus::Tls {
            use gpui::accesskit::Toggled;
            assert_eq!(
                node.toggled(),
                Some(if checked {
                    Toggled::True
                } else {
                    Toggled::False
                })
            );
        }
        let v = card.read(cx);
        let colors = v.palette.controls;
        let d = v.drawn.borrow();
        let hit = |focus| d.hits.iter().find(|(f, _)| *f == focus).unwrap().1;
        let row = hit(Focus::Tls);
        let box_rect = super::layout::form_fields::check_box(row, v.scale);
        let mark = d.boxes.iter().find(|b| b.rect == box_rect).unwrap();
        assert_eq!(mark.edge, None);
        assert_eq!(mark.border, colors.off);
        assert_eq!(mark.border_width, if checked { 0. } else { 2. });
        assert_eq!(
            mark.radius,
            crate::controls::control_radius(v.palette.radius, crate::controls::Radius::Small)
        );
        let row = d.boxes.iter().find(|b| b.rect == row).unwrap();
        assert_eq!(row.edge, (focused == Focus::Tls).then_some(colors.focus));
        if focused == Focus::Connect {
            let rect = hit(focused);
            let plate = d.boxes.iter().find(|b| b.rect == rect).unwrap();
            assert_eq!(plate.edge, None);
            assert_eq!(plate.fill, colors.focus);
            assert_eq!(plate.border_width, 0.);
            assert!(!d.boxes.iter().any(|ring| {
                ring.rect.x == rect.x - 4.
                    && ring.rect.y == rect.y - 4.
                    && ring.rect.w == rect.w + 8.
                    && ring.rect.h == rect.h + 8.
                    && ring.border == colors.focus
                    && ring.border_width == crate::controls::EDGE
            }));
            let label = d.text.iter().find(|text| text.source == label).unwrap();
            let clip = label.clip.unwrap();
            let left = clip.x - rect.x;
            let right = rect.x + rect.w - (clip.x + clip.w);
            assert!((left - 10. * v.scale).abs() < 0.01);
            assert!((left - right).abs() < 0.01, "{left} vs {right}");
            assert!(left > plate.border_width && right > plate.border_width);
            let width = label.run.line().width.as_f32();
            if label.source == long_caption {
                assert!(width > clip.w && clip.w > 0.);
                assert_eq!(label.rect.x, clip.x);
            } else {
                let offset = label.rect.x - clip.x;
                assert!((2. * offset - (clip.w - width)).abs() < 0.01);
            }
        }
        for control in [Focus::Discover, Focus::Cancel, Focus::Host] {
            let rect = hit(control);
            let plate = d.boxes.iter().find(|b| b.rect == rect).unwrap();
            assert!(!plate.square_leading);
            let active = control == focused;
            if active && control != Focus::Host {
                assert_eq!(plate.border_width, 0.);
                assert_eq!(plate.edge, None);
                assert_eq!(plate.fill, colors.secondary_focus[0]);
            } else {
                assert_eq!(plate.border_width, if active { 2. } else { 1. });
                assert_eq!(
                    plate.border,
                    if active { colors.focus } else { colors.bezel }
                );
            }
        }
    };
    cx.update(|window, cx| check(window, cx, Focus::Tls, false));
    cx.simulate_keystrokes("space");
    cx.update(|window, cx| check(window, cx, Focus::Tls, true));
    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| check(window, cx, Focus::Discover, true));
    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| check(window, cx, Focus::Cancel, true));
    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| check(window, cx, Focus::Connect, true));
    cx.update(|window, cx| {
        use super::drawing::{Drawn, Rect};
        let view = card.read(cx);
        let mut drawn = Drawn {
            scale: view.scale,
            ..Drawn::default()
        };
        let rect = Rect {
            x: 0.,
            y: 0.,
            w: 160. * view.scale,
            h: 30.,
        };
        drawn.button(Focus::Connect, rect, "Connect", view, window);
        let label = &drawn.text[0];
        let width = label.run.line().width.as_f32();
        assert!(label.rect.x > label.clip.unwrap().x);
        assert!((2. * label.rect.x + width - rect.w).abs() < 0.01);
    });
    cx.simulate_resize(size(px(515.), px(770.)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        card.update(cx, |view, cx| {
            view.words.connect = long_caption.into();
            view.changed(cx);
        });
        check(window, cx, Focus::Connect, true);
    });
}

#[gpui::test]
fn latte_hover_paints_the_resolved_protocol_fill_and_ink(cx: &mut TestAppContext) {
    use crate::{
        g2::file_ops::palette::CardPalette,
        palette::{color, Theme},
    };
    use flea::theme::ratio;
    use gpui::{point, Modifiers};

    let (_root, catalog) = input_tests::catalog();
    let theme = Theme::from_text("background='#eff1f5'\nforeground='#4c4f69'\naccent='#1e66f5'");
    let (card, cx) = cx.add_window_view(|window, cx| {
        let palette = CardPalette::from_theme(&window.text_style(), theme, 8.);
        NetworkView::new(catalog, palette, cx)
    });
    cx.simulate_resize(size(px(850.), px(770.)));
    let target = Focus::Protocol(4);
    let (at, option_x) = cx.update(|window, cx| {
        card.update(cx, |view, cx| {
            view.open(window, cx);
        });
        window.refresh();
        window.draw(cx).clear(cx);
        let drawn = card.read(cx).drawn.borrow();
        let (_, hit) = drawn
            .hits
            .iter()
            .find(|(focus, _)| *focus == target)
            .unwrap();
        (
            point(
                px(drawn.origin.0 + hit.x + hit.w / 2.),
                px(drawn.origin.1 + hit.y + hit.h / 2.),
            ),
            hit.x,
        )
    });
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let view = card.read(cx);
        assert_eq!(view.hovered, Some(target));
        assert_eq!(view.model.focus, Focus::Host);
        let drawn = view.drawn.borrow();
        let plate = drawn.boxes.iter().find(|b| b.rect.x == option_x).unwrap();
        let label = drawn
            .text
            .iter()
            .find(|t| t.source.as_ref() == view.words.protocols[4])
            .unwrap();
        assert_eq!(plate.fill, view.palette.controls.segments.hover);
        assert_eq!(label.ink, view.palette.controls.segments.hover_ink);
        assert!(ratio(color(label.ink), color(plate.fill)) >= 4.5);
    });
}

#[gpui::test]
fn protocol_focus_wash_keeps_square_leading_corners_at_fifteen_pixel_rounding(
    cx: &mut TestAppContext,
) {
    let (_root, catalog) = input_tests::catalog();
    let (card, cx) = cx.add_window_view(|_, cx| {
        let mut palette = input_tests::palette();
        palette.radius = 15.;
        NetworkView::new(catalog, palette, cx)
    });
    cx.simulate_resize(size(px(850.), px(770.)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        card.update(cx, |view, cx| {
            view.open(window, cx);
            view.model.focus = Focus::Protocol(0);
            view.changed(cx);
        });
        window.refresh();
        window.draw(cx).clear(cx);
        let view = card.read(cx);
        let drawn = view.drawn.borrow();
        let wash = drawn.boxes.iter().find(|b| b.edge.is_some()).unwrap();
        assert!(wash.square_leading);
        assert_eq!(wash.border_width, 0.);
        assert_eq!(wash.edge, Some(view.palette.controls.focus));
        let scale = window.scale_factor();
        let trailing = px(wash.radius).scale(scale);
        let leading = px(0.).scale(scale);
        assert!(window.painted_quads().iter().any(|quad| {
            quad.background.as_solid() == Some(wash.fill)
                && quad.border_widths == gpui::Edges::all(leading)
                && quad.corner_radii
                    == gpui::Corners {
                        top_left: leading,
                        bottom_left: leading,
                        top_right: trailing,
                        bottom_right: trailing,
                    }
        }));
    });
}

#[path = "compact_control_tests.rs"]
mod compact;
