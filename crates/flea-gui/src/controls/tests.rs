use super::*;

struct FieldProbe {
    corner: f32,
    focused: bool,
}

impl gpui::Render for FieldProbe {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let theme = crate::palette::Theme::default();
        let colors = Colors::for_theme(theme, theme.surface, theme.foreground);
        let field = div()
            .debug_selector(|| "shared-text-field".into())
            .w(px(100.))
            .h(px(30.));
        text_field(field, colors, self.corner, self.focused)
    }
}

#[gpui::test]
fn text_field_fill_and_outline_share_all_four_corners(cx: &mut gpui::TestAppContext) {
    for (corner, focused) in [(0., false), (0., true), (8., false), (8., true)] {
        let (_, mut cx) = cx.add_window_view(|_, _| FieldProbe { corner, focused });
        let (scale, quads) = crate::presentation::frame_gate::capture(&mut cx);
        let bounds = cx.debug_bounds("shared-text-field").unwrap().scale(scale);
        let expected = gpui::Corners::all(gpui::ScaledPixels(
            control_radius(corner, Radius::Standard) * scale,
        ));
        let fill = quads
            .iter()
            .find(|quad| quad.bounds == bounds && !quad.background.is_transparent())
            .expect("the field has a fill");
        assert_eq!(fill.corner_radii, expected);
        let width = if focused { 2. } else { 1. };
        let outline = quads
            .iter()
            .find(|quad| quad.bounds == bounds && quad.border_widths.top.0 > 0.)
            .expect("the field has an outline");
        assert_eq!(outline.corner_radii, expected);
        assert_eq!(
            outline.border_widths,
            gpui::Edges::all(gpui::ScaledPixels(width * scale))
        );
    }
}

#[test]
fn centered_icon_origins_snap_at_both_body_sizes() {
    for scale in [1., 1.25, 1.5, 2.] {
        let mut cx = crate::list::bench::real_cx();
        let handle = cx.add_window(|_, _| gpui::Empty);
        cx.update_window(handle.into(), |_, window, _| {
            window.set_scale_factor(scale);
            for body in [14., 20.] {
                for (slot, glyph) in [(37., 18.), (29., 16.), (19., 18.), (31., 19.)] {
                    let size = px(glyph * body / 14.);
                    let offset = px((slot - glyph) * body / 28.);
                    let bounds = Bounds::new(gpui::point(offset, offset), gpui::size(size, size));
                    let aligned = snapped(bounds, window);
                    assert_eq!(aligned.size, bounds.size);
                    for axis in [aligned.origin.x, aligned.origin.y] {
                        let device = f32::from(axis) * scale;
                        assert!((device - device.round()).abs() < 0.001);
                        assert!((device - f32::from(offset) * scale).abs() <= 0.501);
                    }
                }
            }
        })
        .unwrap();
    }
}

#[test]
fn control_radii_keep_concentric_corners_at_each_compositor_stop() {
    for (corner, expected) in [
        (0., [0., 0., 0., 0.]),
        (4., [4., 3., 7., 2.]),
        (8., [5., 3., 8., 4.]),
        (14., [5., 3., 8., 4.]),
    ] {
        assert_eq!(
            [
                Radius::Standard,
                Radius::Small,
                Radius::Well(3.),
                Radius::Keycap
            ]
            .map(|kind| control_radius(corner, kind)),
            expected
        );
    }
}
