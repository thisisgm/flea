use super::*;
use crate::window::root::Root;
use gpui::{px, size, AppContext, VisualTestContext};

fn many_peers(id: u64, count: usize) -> String {
    let devices = (0..count)
        .map(|index| {
            format!(
                r#"{{"name":"Device {index}","address":"10.0.0.{}"}}"#,
                index + 1
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(r#"{{"t":"localsendpeers","id":{id},"peers":[{devices}],"reason":""}}"#)
}

#[gpui::test]
fn keyboard_selection_reveals_a_row_outside_the_bounded_list(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let handle = cx.add_window(|_, cx| Root {
        shell: cx.new(|cx| seeded(backend, cx)),
    });
    let entity = handle.update(cx, |root, _, _| root.shell.clone()).unwrap();
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.simulate_resize(size(px(800.), px(500.)));
    open(&entity, &mut visual);
    let id = asked(&mut lines);
    feed(&mut visual, &entity, many_peers(id, 20));
    visual.run_until_parked();

    // Child zero is the fixed caption; child 20 is the last of the twenty device rows.
    let (body, selected, offset) = entity.read_with(&visual, |shell, _| {
        let card = &shell.menu.providers.localsend;
        (
            card.scroll.bounds(),
            card.scroll.bounds_for_item(20).unwrap(),
            card.scroll.offset(),
        )
    });
    assert!(f32::from(selected.bottom() + offset.y) > f32::from(body.bottom()));

    entity.update_in(&mut visual, |shell, window, cx| {
        for _ in 0..19 {
            assert!(shell.localsend_key(&key("down"), window, cx));
        }
    });
    visual.run_until_parked();
    let (body, selected, offset) = entity.read_with(&visual, |shell, _| {
        let card = &shell.menu.providers.localsend;
        (
            card.scroll.bounds(),
            card.scroll.bounds_for_item(20).unwrap(),
            card.scroll.offset(),
        )
    });
    assert!(f32::from(offset.y) < 0.);
    assert!(f32::from(selected.top() + offset.y) >= f32::from(body.top()));
    assert!(f32::from(selected.bottom() + offset.y) <= f32::from(body.bottom()));
}
