use super::*;

#[test]
fn flash_paints_disjoint_translucent_strip_and_body_grounds() {
    use crate::window::glass::{assert_translucent_ground, test_translucent};

    let mut cx = real_cx();
    let mut theme = latte();
    theme.surface.l = (theme.surface.l - 0.08).clamp(0., 1.);
    let chrome = theme.chrome();
    assert_ne!(chrome, theme.background);
    let handle = cx.open_window(size(px(908.), px(673.)), |window, cx| {
        test_translucent(window, cx, theme);
        LiveFlash::with_targets(vec![fit(), small()], false)
    });
    let visual = VisualTestContext::from_window(handle.into(), &cx);
    visual.run_until_parked();
    handle
        .update(&mut cx, |_, window, _| {
            assert_translucent_ground(window, chrome);
            assert_translucent_ground(window, theme.background);
            let quads = window.painted_quads();
            let scale = window.scale_factor();
            let opaque = |mut ink: gpui::Hsla| {
                ink.a = 1.;
                ink
            };
            for (y, expected) in [(15., chrome), (400., theme.background)] {
                let at = gpui::point(px(800.), px(y)).scale(scale);
                let grounds: Vec<_> = quads
                    .iter()
                    .filter(|quad| {
                        quad.bounds.contains(&at) && quad.content_mask.bounds.contains(&at)
                    })
                    .filter_map(|quad| quad.background.as_solid())
                    .filter(|ink| {
                        ink.a > 0.
                            && ink.a < 1.
                            && [chrome, theme.background].contains(&opaque(*ink))
                    })
                    .map(opaque)
                    .collect();
                assert_eq!(grounds, [expected], "Listing grounds at y={y}");
            }
        })
        .unwrap();
}
