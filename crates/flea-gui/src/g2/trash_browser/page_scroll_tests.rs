//! Page scrolling is scoped to the rows of the mounted Trash list.
use super::{answer, draw, opened, real_cx, root, shell};
use gpui::{point, px, size, ScrollDelta, ScrollEvent, VisualTestContext};

#[test]
fn page_scroll_trash_uses_the_list_height() {
    let mut cx = real_cx();
    let window = root(&mut cx);
    opened(&mut cx, window);
    shell(&mut cx, window, |shell, _, cx| {
        shell.trash.as_ref().unwrap().pane.update(cx, |pane, cx| {
            pane.action("reload", false, cx);
        });
    });
    let rows = (0..100)
        .map(|i| {
            format!(r#"{{"uri":"trash:///{i}","original":"/fixture/{i}","identity":"id-{i}"}}"#)
        })
        .collect::<Vec<_>>()
        .join(",");
    answer(
        &mut cx,
        window,
        "list",
        &format!(r#", "total":100,"start":0,"rows":[{rows}]"#),
    );
    answer(&mut cx, window, "summary", r#", "bytes":0,"partial":false"#);
    let mut moved = Vec::new();
    let mut expected = Vec::new();
    for height in [540., 780.] {
        let mut visual = VisualTestContext::from_window(window.into(), &cx);
        visual.simulate_resize(size(px(960.), px(height)));
        draw(&mut cx, window);
        let (bounds, before) = shell(&mut cx, window, |shell, window, cx| {
            let pane = shell.trash.as_ref().unwrap().pane.read(cx);
            let bounds = pane.paint.borrow().bounds.unwrap();
            assert!(bounds.size.height < window.viewport_size().height);
            (bounds, pane.view().scroll_y)
        });
        visual.simulate_event(ScrollEvent {
            position: bounds.center(),
            delta: ScrollDelta::Pages(point(0., -1.)),
            ..Default::default()
        });
        let after = shell(&mut cx, window, |shell, _, cx| {
            shell.trash.as_ref().unwrap().pane.read(cx).view().scroll_y
        });
        moved.push(after - before);
        expected.push(f32::from(bounds.size.height));
    }
    assert_eq!(moved, expected);
}
