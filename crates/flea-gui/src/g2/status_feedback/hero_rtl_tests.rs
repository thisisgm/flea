use super::{EmptyHero, PROBE_LEFT};
use crate::g2::status_feedback::{
    caption_tests::shaped,
    hero_tests::frame,
    test_root::{fallback, root},
};
use gpui::{px, size, AppContext, TestAppContext};

#[gpui::test]
fn mirrored_empty_caption_keeps_the_shaped_arabic_line_in_order(cx: &mut TestAppContext) {
    let root = root();
    std::fs::create_dir_all(root.join("catalog/ar")).unwrap();
    std::fs::write(
        root.join("catalog/ar/flea.json"),
        r#"{"pane.empty.initial":"لا شيء هنا بعد"}"#,
    )
    .unwrap();
    let catalog = fallback(&root, "ar");
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        cx.set_global(super::super::EmptyLook {
            omi: false,
            rotate: true,
        });
    });
    let handle = cx.add_window(|window, cx| {
        window.set_layout_mirrored(true);
        window.set_rem_size(px(14.));
        EmptyHero::new(&catalog, cx)
    });
    handle
        .update(cx, |hero, _, cx| hero.show(true, cx))
        .unwrap();
    cx.platform()
        .window(handle.into())
        .unwrap()
        .simulate_resize(size(px(908.), px(619.)));
    frame(cx, handle);
    let caption = handle
        .update(cx, |hero, _, _| hero.painted.get("caption").unwrap())
        .unwrap();
    assert_eq!(caption.text.as_ref(), "لا شيء هنا بعد");
    let line = shaped(cx, handle, caption.text);
    assert_eq!(caption.bounds.size.width, line.width);
    cx.update_window(handle.into(), |_, window, cx| {
        PROBE_LEFT.set(true);
        window.refresh();
        window.draw(cx);
        PROBE_LEFT.set(false);
        let scale = window.scale_factor();
        let left = f32::from(window.viewport_size().width - caption.bounds.right());
        let top = f32::from(caption.bounds.top());
        assert!(
            window.painted_quads().iter().any(|quad| {
                let bounds = quad.bounds;
                (bounds.origin.x.0 / scale - left).abs() < 1.
                    && (bounds.origin.y.0 / scale - top).abs() < 1.
                    && (bounds.size.width.0 / scale - 1.).abs() < 0.5
            }),
            "the caption's left edge moved to its right"
        );
    })
    .unwrap();
}
