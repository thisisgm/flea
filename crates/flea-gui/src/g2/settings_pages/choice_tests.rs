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
        let target = physical(cell);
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
                quad.bounds == target && quad.background.as_solid() == Some(ink.controls.pill)
            }),
            "the lifted pill identifies the value of {id}"
        );
        assert!(!quads.iter().any(|q| {
            q.background.as_solid() == Some(ink.controls.pill_ink)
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
        let (view, cx) = app.add_window_view(|window, cx| {
            window.set_scale_factor(scale);
            window.set_layout_mirrored(language == "ar");
            let view = SettingsView::new(settings_in(language), cx);
            window.focus(&view.focus, cx);
            view
        });
        cx.simulate_resize(size(px(900.), px(730.)));
        check_choice(&view, cx, "rememberPerFolder", 1, true);
        let compact = check_choice(&view, cx, "density", 1, false);
        cx.simulate_keystrokes("j");
        assert_eq!(check_choice(&view, cx, "density", 1, true), compact);
        cx.simulate_keystrokes("enter j");
        check_choice(&view, cx, "density", 2, false);
        view.update(cx, |view, cx| {
            view.typeface = Typeface::omarchy_default().at_base(9);
            cx.notify();
        });
        check_choice(&view, cx, "columnsLimit", 1, false);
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
    check_choice(&view, cx, "preview.thumbSize", 1, false);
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
    check_choice(&view, cx, "preview.thumbSize", 3, true);
    assert_eq!(before, sizes(cx));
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
