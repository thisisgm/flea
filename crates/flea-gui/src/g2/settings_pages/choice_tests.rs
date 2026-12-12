//! Inspect the selected segment's painted fill against the actual row and choice boxes.
use super::{geometry_tests::settings_in, scroll_tests::draw, Ink, SettingsView};
use crate::{
    list::{bench, Typeface},
    palette::Theme,
};
use gpui::{px, size, Bounds, Entity, Modifiers, Pixels, VisualTestContext};

fn check_fill(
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
        let row = physical(row);
        // Text probes measure inside the one-pixel choice frame.
        let target = physical(if id == "view" {
            cell
        } else {
            cell.dilate(px(1.))
        });
        let ink = Ink::inherited(&window.text_style(), *cx.global::<Theme>());
        let mut fills = window.painted_quads().into_iter().filter(|quad| {
            quad.bounds.is_contained_within(&row)
                && quad.background.as_solid() == Some(ink.selected)
        });
        let selected = fills.next().expect("selected choice has a fill");
        assert!(
            fills.next().is_none(),
            "only one choice has the selected fill"
        );
        assert_eq!(selected.bounds, target);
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
        check_fill(&view, cx, "view", 0, true);
        let compact = check_fill(&view, cx, "density", 1, false);
        cx.simulate_keystrokes("j j");
        assert_eq!(check_fill(&view, cx, "density", 1, true), compact);
        cx.simulate_keystrokes("enter j");
        check_fill(&view, cx, "density", 2, false);
        view.update(cx, |view, cx| {
            view.typeface = Typeface::omarchy_default().at_base(9);
            cx.notify();
        });
        check_fill(&view, cx, "columnsLimit", 1, false);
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
    check_fill(&view, cx, "preview.thumbSize", 1, false);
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
    check_fill(&view, cx, "preview.thumbSize", 3, true);
    assert_eq!(before, sizes(cx));
}
