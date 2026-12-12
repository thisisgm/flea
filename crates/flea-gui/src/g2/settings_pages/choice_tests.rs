//! Inspect the selected segment's painted line against the actual row and choice boxes.
use super::{geometry_tests::settings_in, scroll_tests::draw, Ink, SettingsView};
use crate::{
    list::{bench, Typeface},
    palette::{color, Theme},
};
use flea::theme::ratio;
use gpui::{px, size, Bounds, Entity, Modifiers, Pixels, VisualTestContext};

fn check_line(
    view: &Entity<SettingsView>,
    cx: &mut VisualTestContext,
    id: &str,
    selected: usize,
    focused: bool,
) -> Bounds<Pixels> {
    draw(cx);
    let (row, cell, width) = view.read_with(cx, |view, _| {
        let panel = &view.panel;
        assert_eq!(panel.rows[panel.cursor].id == id, focused);
        (
            view.probe.bounds(&format!("row:{id}")).unwrap(),
            view.probe
                .bounds(&format!("choice:{id}:{selected}"))
                .unwrap(),
            panel.scale.of(super::geometry::VIEW_MARK),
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
        let row = physical(row);
        let target = physical(cell);
        let ink = Ink::inherited(&window.text_style(), *cx.global::<Theme>());
        let mut lines = window.painted_quads().into_iter().filter(|quad| {
            quad.bounds.is_contained_within(&row)
                && quad.bounds.size.height.0 == 2. * scale
                && quad.background.as_solid() == Some(ink.accent_frame)
        });
        let line = lines.next().expect("the selection is visible");
        assert!(lines.next().is_none(), "a peer has a second underline");
        let b = line.bounds;
        assert_eq!(b.size.width.0, (width * scale).round());
        for edge in [b.origin.x.0, b.origin.y.0] {
            assert!((edge - edge.round()).abs() < 0.001);
        }
        assert!((b.center().x.0 - target.center().x.0).abs() <= 0.51);
        assert!(b.top() > target.bottom());
        let surface = color(ink.surface);
        let ground = if focused {
            color(ink.hover).over(surface)
        } else {
            surface
        };
        let stroke = color(line.background.as_solid().unwrap()).over(ground);
        assert!(ratio(stroke.quantized(), ground.quantized()) >= 3.);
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
        let (view, cx) = app.add_window_view(|window, cx| {
            window.set_scale_factor(scale);
            window.set_layout_mirrored(language == "ar");
            let view = SettingsView::new(settings_in(language), cx);
            window.focus(&view.focus, cx);
            view
        });
        cx.simulate_resize(size(px(900.), px(730.)));
        check_line(&view, cx, "view", 0, true);
        let compact = check_line(&view, cx, "density", 1, false);
        cx.simulate_keystrokes("j j");
        assert_eq!(check_line(&view, cx, "density", 1, true), compact);
        cx.simulate_keystrokes("enter j");
        check_line(&view, cx, "density", 2, false);
        view.update(cx, |view, cx| {
            view.typeface = Typeface::omarchy_default().at_base(9);
            cx.notify();
        });
        check_line(&view, cx, "columnsLimit", 1, false);
    }
}

#[test]
fn six_size_choices_keep_their_hit_boxes_when_the_long_label_is_selected() {
    let mut app = bench::real_cx();
    app.update(|cx| cx.set_global(Theme::default()));
    let (view, cx) = app.add_window_view(|window, cx| {
        window.set_scale_factor(1.);
        let mut panel = settings_in("en");
        panel.show_section("preview");
        SettingsView::new(panel, cx)
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    check_line(&view, cx, "preview.thumbSize", 1, false);
    let sizes = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            (0..6)
                .map(|i| {
                    view.probe
                        .bounds(&format!("choice:preview.thumbSize:{i}"))
                        .unwrap()
                })
                .collect::<Vec<_>>()
        })
    };
    let before = sizes(cx);
    cx.simulate_click(before[3].center(), Modifiers::none());
    check_line(&view, cx, "preview.thumbSize", 3, true);
    assert_eq!(before, sizes(cx));
}
