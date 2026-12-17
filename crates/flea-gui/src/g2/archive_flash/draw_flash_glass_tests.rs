use super::*;

#[test]
fn flash_paints_a_translucent_listing_ground() {
    use crate::window::glass::{assert_translucent_ground, test_translucent};

    let mut cx = real_cx();
    let theme = latte();
    let handle = cx.open_window(size(px(908.), px(673.)), |window, cx| {
        test_translucent(window, cx, theme);
        LiveFlash::with_targets(vec![fit(), small()], false)
    });
    let visual = VisualTestContext::from_window(handle.into(), &cx);
    visual.run_until_parked();
    handle
        .update(&mut cx, |_, window, _| {
            assert_translucent_ground(window, theme.surface);
        })
        .unwrap();
}
