//! Selection uses the existing glyph or chip ink inside a single row highlight.
use super::{geometry_tests::settings_in, scroll_tests::draw, Ink, SettingsView};
use crate::{
    list::{bench, Typeface},
    palette::Theme,
};
use gpui::{px, size, Bounds, Entity, Modifiers, Pixels, VisualTestContext};

fn check_choice(
    view: &Entity<SettingsView>,
    cx: &mut VisualTestContext,
    id: &str,
    selected: usize,
    focused: bool,
) -> Bounds<Pixels> {
    draw(cx);
    let (row, cell) = view.read_with(cx, |view, _| {
        let panel = &view.panel;
        assert_eq!(panel.rows[panel.cursor].id == id, focused);
        (
            view.probe.bounds(&format!("row:{id}")).unwrap(),
            view.probe
                .bounds(&format!("choice:{id}:{selected}"))
                .unwrap(),
        )
    });
    cx.update(|window, cx| {
        let scale = window.scale_factor();
        // The probe stores logical boxes, while the renderer reports device quads.
        let physical = |mut bounds: Bounds<Pixels>| {
            if window.layout_mirrored() {
                bounds.origin.x = window.viewport_size().width - bounds.right();
            }
            bounds.scale(scale)
        };
        let ring = physical(row.dilate(px(-1.)));
        let row = physical(row);
        let mut thumb = cell;
        let thumb_h = px(crate::controls::SegmentMetrics::scaled(
            f32::from(view.read(cx).typeface.body) / 14.,
        )
        .thumb_h);
        thumb.origin.y += (cell.size.height - thumb_h) / 2.;
        thumb.size.height = thumb_h;
        let target = physical(thumb);
        let ink = Ink::inherited(&window.text_style(), *cx.global::<Theme>());
        let quads = window.painted_quads();
        assert!(
            !quads.iter().any(|quad| {
                (quad.bounds == ring || quad.bounds == target)
                    && quad.border_color.a > 0.
                    && quad.border_widths.left.0 > 0.
            }),
            "row and option must be ring-free for {id}"
        );
        assert!(
            quads.iter().any(|quad| {
                quad.bounds == target
                    && quad.background.as_solid() == Some(ink.controls.segments.thumb)
            }),
            "the lifted pill identifies the value of {id}"
        );
        assert!(!quads.iter().any(|q| {
            q.background.as_solid() == Some(ink.controls.segments.thumb_ink)
                && q.bounds.bottom() == target.bottom()
                && q.bounds.size.height.0 == 2. * scale
                && target.contains(&q.bounds.center())
        }));
        assert_eq!(
            quads.iter().any(|quad| {
                quad.bounds.size.width.0 <= 2.5 * scale
                    && quad.bounds.size.height == row.size.height
                    && (quad.bounds.origin.y.0 - row.origin.y.0).abs() <= 1.
                    && quad.background.as_solid() == Some(ink.controls.focus)
            }),
            focused,
            "the row owns focus for {id}"
        );
    });
    cell
}

#[test]
fn density_selection_survives_focus_and_follows_the_value_in_both_directions() {
    for (language, scale, colors) in [
        (
            "en",
            1.,
            "background='#13141c'\nforeground='#a9b1d6'\naccent='#7aa2f7'",
        ),
        (
            "ar",
            1.5,
            "background='#e3e4e8'\nforeground='#4c4f69'\naccent='#b4c6eb'",
        ),
    ] {
        let mut app = bench::real_cx();
        app.update(|cx| cx.set_global(Theme::from_text(colors)));
        let (view, mut cx) = app.add_window_view(|window, cx| {
            window.activate_window();
            window.set_scale_factor(scale);
            window.set_layout_mirrored(language == "ar");
            let view = SettingsView::new(settings_in(language), cx);
            window.focus(&view.focus, cx);
            view
        });
        cx.simulate_resize(size(px(900.), px(730.)));
        check_choice(&view, &mut cx, "rememberPerFolder", 1, true);
        let compact = check_choice(&view, &mut cx, "density", 1, false);
        cx.simulate_keystrokes("j");
        assert_eq!(check_choice(&view, &mut cx, "density", 1, true), compact);
        cx.simulate_keystrokes("enter j");
        check_choice(&view, &mut cx, "density", 2, false);
        view.update(&mut cx, |view, cx| {
            view.typeface = Typeface::omarchy_default().at_base(9);
            cx.notify();
        });
        check_choice(&view, &mut cx, "columnsLimit", 1, false);
    }
}

#[test]
fn six_size_choices_open_a_checked_menu_and_only_write_on_pick() {
    let mut app = bench::real_cx();
    app.update(|cx| cx.set_global(Theme::default()));
    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        window.set_scale_factor(1.);
        let mut panel = settings_in("en");
        panel.show_section("preview");
        SettingsView::new(panel, cx)
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.run_until_parked_with_frame();
    let target = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.probe.bounds("step:preview.thumbSize").unwrap()
        })
    };
    let before = target(&mut cx);
    cx.simulate_click(before.center(), Modifiers::none());
    cx.update(|window, cx| window.draw(cx));
    view.read_with(&cx, |view, _| {
        let menu = view.choice_menu.menu.borrow();
        let card = menu.card.as_ref().expect("thumbnail size menu");
        assert_eq!(card.entries.len(), 6);
        assert_eq!(card.cursor, Some(1));
        assert_eq!(card.entries[1].check, Some(true));
    });
    cx.simulate_keystrokes("down escape");
    view.read_with(&cx, |view, _| {
        assert!(!view.choice_menu.opened());
        assert_eq!(
            view.panel
                .rows
                .iter()
                .find(|row| row.id == "preview.thumbSize")
                .unwrap()
                .selected,
            "medium"
        );
    });
    for expected in ["large", "xlarge"] {
        cx.simulate_click(before.center(), Modifiers::none());
        cx.simulate_keystrokes("down enter");
        cx.update(|window, cx| window.draw(cx));
        view.read_with(&cx, |view, _| {
            let row = view
                .panel
                .rows
                .iter()
                .find(|row| row.id == "preview.thumbSize")
                .unwrap();
            assert_eq!(row.selected, expected);
            assert!(view.probe.bounds("choice:preview.thumbSize:0").is_none());
        });
        assert_eq!(target(&mut cx), before);
    }
    cx.simulate_click(before.center(), Modifiers::none());
    cx.update(|window, cx| window.draw(cx));
    assert!(view.read_with(&cx, |view, _| view.choice_menu.opened()));
    cx.simulate_resize(size(px(640.), px(480.)));
    cx.update(|window, cx| window.draw(cx));
    assert!(!view.read_with(&cx, |view, _| view.choice_menu.opened()));
    assert!(cx.debug_bounds("settings-choice-menu").is_none());
}

#[test]
fn inactive_choices_stay_legible_on_the_keyboard_row() {
    use crate::palette::color;
    use flea::theme::ratio;
    for (surface, foreground, accent, mark, text) in [
        (0x13141c, 0xa9b1d6, 0x7aa2f7, 0x6d718b, 0x7e8298),
        (0xe3e4e8, 0x4c4f69, 0x1e66f5, 0x72737d, 0x656978),
    ] {
        let ink = Ink::mixed(Ink {
            surface: gpui::rgb(surface).into(),
            foreground: gpui::rgb(foreground).into(),
            accent: gpui::rgb(accent).into(),
            muted_frame: gpui::rgb(mark).into(),
            muted: gpui::rgb(text).into(),
            ..Ink::default()
        });
        let ground = color(ink.foreground.opacity(crate::controls::ROW_FOCUS))
            .over(color(ink.surface))
            .quantized();
        let focused = ink.focused_row();
        assert!(ratio(color(focused.muted_frame).quantized(), ground) >= 3.7);
        assert!(ratio(color(focused.muted).quantized(), ground) >= 4.5);
        assert_eq!(focused.controls, ink.controls);
        assert_eq!(focused.wash14, ink.wash14);
    }
}

#[gpui::test]
fn compact_hit_floor_settings_choices_and_display_ruler(app: &mut gpui::TestAppContext) {
    app.update(|cx| cx.set_global(Theme::default()));
    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        window.set_scale_factor(1.);
        SettingsView::new(
            super::tests::panel(r#"{"display":{"textSize":{"mode":14}}}"#),
            cx,
        )
    });
    cx.simulate_resize(size(px(1280.), px(820.)));
    for body in [9, 10, 12, 14] {
        for (section, id) in [
            ("view", "rememberPerFolder"),
            ("view", "columnsLimit"),
            ("display", "textStop"),
        ] {
            view.update(&mut cx, |view, cx| {
                view.typeface = Typeface::omarchy_default().at_base(body);
                view.panel.show_section(section);
                cx.notify();
            });
            draw(&mut cx);
            let (point, expected) = view.read_with(&cx, |view, _| {
                let row = view.panel.rows.iter().find(|row| row.id == id).unwrap();
                let ruler = section == "display";
                let count = if ruler {
                    row.stops.len()
                } else {
                    row.labels.len()
                };
                let hits: Vec<_> = (0..count)
                    .map(|i| {
                        let name = if ruler {
                            format!("ruler-hit:{}", row.stops[i])
                        } else {
                            format!("choice:{id}:{i}")
                        };
                        view.probe.clipped(&name).unwrap()
                    })
                    .collect();
                let metrics = crate::controls::SegmentMetrics::scaled(body as f32 / 14.);
                let points = crate::controls::segment_hit_points(&hits, metrics.thumb_h);
                let initial = if ruler {
                    row.index
                } else {
                    row.labels
                        .iter()
                        .position(|label| *label == row.value)
                        .unwrap()
                };
                let pick = (initial + 1) % count;
                (points[pick], pick)
            });
            cx.simulate_click(point, Modifiers::none());
            view.read_with(&cx, |view, _| {
                let ruler = section == "display";
                let row = view.panel.rows.iter().find(|row| row.id == id).unwrap();
                if ruler {
                    assert_eq!(row.index, expected);
                } else {
                    assert_eq!(row.value, row.labels[expected]);
                }
            });
        }
    }
}
