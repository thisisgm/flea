use super::*;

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
