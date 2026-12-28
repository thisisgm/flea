use super::*;
use flea::ui_logic_rail_places::order::Heading;
use gpui::{point, px, Modifiers, TestAppContext};

fn sections(device: &str) -> Vec<RailSection> {
    [
        (Heading::Key("places.heading.network"), "NAS"),
        (Heading::Plugin("Tailnet".into()), device),
    ]
    .into_iter()
    .map(|(heading, label)| RailSection {
        heading,
        rows: vec![RailEntry {
            label: label.into(),
            path: format!("/{label}"),
            ..Default::default()
        }],
    })
    .collect()
}

#[gpui::test]
fn rail_headings_hide_rows_independently_and_restore_fresh_contents(cx: &mut TestAppContext) {
    let (producer, cx) = cx.add_window_view(|_, cx| {
        Producer::from_sections(
            Arc::new(crate::test_catalogs::english()),
            sections("Laptop"),
            "/bin/false".into(),
            cx,
        )
    });
    let click = |section, cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let at = producer.read_with(cx, |p, _| {
            let laid = p.laid.borrow();
            let h = laid.headers.iter().find(|h| h.section == section).unwrap();
            point(
                px(h.rect.x + 2.),
                px(h.rect.y + h.top_padding + h.text_height / 2.),
            )
        });
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    };
    click(0, cx);
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let plus = producer.read_with(cx, |p, _| {
        let laid = p.laid.borrow();
        let add = laid.headers[0].add.unwrap();
        point(px(add.x + add.width / 2.), px(add.y + add.height / 2.))
    });
    cx.simulate_mouse_down(plus, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(plus, MouseButton::Left, Modifiers::none());
    producer.read_with(cx, |p, _| {
        assert_eq!(p.model.borrow().add_presses, 1);
        assert_eq!(p.count(), 1);
        assert_eq!(p.entry_at(0).unwrap().label, "Laptop");
    });
    click(1, cx);
    producer.update(cx, |p, cx| {
        assert_eq!(p.count(), 0);
        p.replace_sections(sections("Desktop"), cx);
        assert_eq!(p.count(), 0);
        assert!(p.drain_events().is_empty());
    });
    click(1, cx);
    producer.read_with(cx, |p, _| {
        assert_eq!(p.count(), 1);
        assert_eq!(p.entry_at(0).unwrap().label, "Desktop");
    });
    click(0, cx);
    producer.update(cx, |p, cx| {
        assert_eq!(p.count(), 2);
        assert!(p.drain_events().is_empty());
        p.set_cursor(1, cx);
        assert!(p.heading_key("left", cx));
        assert!(p.heading_key("enter", cx));
        assert_eq!(p.cursor(), None);
        assert_eq!(p.count(), 1);
        assert!(p.heading_key("up", cx));
        assert!(p.heading_key("space", cx));
        assert_eq!(p.count(), 0);
        assert!(p.heading_key("down", cx));
        assert!(p.heading_key("right", cx));
        assert_eq!(p.cursor(), Some(0));
        assert_eq!(p.entry_at(0).unwrap().label, "Desktop");
    });
}
