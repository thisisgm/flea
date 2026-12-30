use super::*;

#[test]
fn flash_paints_disjoint_translucent_strip_and_body_grounds() {
    use crate::window::glass::test_glassy;

    let mut cx = real_cx();
    let handle = cx.open_window(size(px(908.), px(673.)), |window, cx| {
        test_glassy(
            window,
            cx,
            "background='#eff1f5'\ndark_background='#e3e4e8'\nforeground='#4c4f69'\naccent='#1e66f5'",
        );
        let mut live = LiveFlash::with_targets(vec![fit(), small()], false);
        live.dual = true;
        live
    });
    let mut visual = VisualTestContext::from_window(handle.into(), &cx);
    visual.run_until_parked_with_frame();
    let strip = visual
        .debug_bounds("op2-flash-strip")
        .expect("the Flash strip");
    handle
        .update(&mut cx, |_, window, cx| {
            let theme = *cx.global::<Theme>();
            let chrome = theme.chrome();
            assert_ne!(chrome, theme.background);
            let alpha = f32::from(theme.glass.wanted_list_alpha) / 255.;
            let quads = window.painted_quads();
            let scale = window.scale_factor();
            let opaque = |mut ink: gpui::Hsla| {
                ink.a = 1.;
                ink
            };
            for (y, expected) in [
                (px(15.), chrome),
                (strip.bottom() - px(0.5), chrome),
                (px(400.), theme.background),
            ] {
                let at = gpui::point(px(800.), y).scale(scale);
                let grounds: Vec<_> = quads
                    .iter()
                    .filter(|quad| {
                        quad.bounds.contains(&at) && quad.content_mask.bounds.contains(&at)
                    })
                    .filter_map(|quad| quad.background.as_solid())
                    .filter(|ink| [chrome, theme.background].contains(&opaque(*ink)))
                    .collect();
                assert_eq!(
                    grounds,
                    [expected.opacity(alpha)],
                    "Listing grounds at y={y:?}"
                );
            }
        })
        .unwrap();
}
