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
fn right_reveals_first_row_of_collapsed_bottom_section(cx: &mut TestAppContext) {
    let mut sections = sections("Laptop");
    sections[0].rows.resize(100, RailEntry::default());
    let (producer, mut cx) = cx.add_window_view(|_, cx| {
        Producer::from_sections(
            Arc::new(crate::test_catalogs::english()),
            sections,
            "/bin/false".into(),
            cx,
        )
    });
    let draw = |cx: &mut gpui::VisualTestContext, ms| {
        cx.advance_clock(std::time::Duration::from_millis(ms));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
        });
    };
    cx.update(|_, cx| cx.set_reduce_motion(false));
    producer.update(&mut cx, |p, cx| {
        p.set_cursor(100, cx);
        assert!(p.heading_key("left", cx));
        assert!(p.heading_key("enter", cx));
    });
    draw(&mut cx, 180);
    producer.update(&mut cx, |p, cx| {
        assert!(p.model.borrow().scroll > 0.);
        assert!(p.heading_key("right", cx));
        assert_eq!(p.cursor(), Some(100));
    });
    draw(&mut cx, 0);
    draw(&mut cx, 15);
    draw(&mut cx, 165);
    producer.read_with(&cx, |p, _| {
        let laid = p.laid.borrow();
        let row = laid.row(100).expect("the selected row must be visible");
        assert!(row.rect.y + row.rect.height <= laid.height);
        assert!(!p.model.borrow().reveal_cursor);
    });
}

#[gpui::test]
fn rail_fold_glides_reverses_and_honors_reduced_motion(cx: &mut TestAppContext) {
    let (producer, mut cx) = cx.add_window_view(|_, cx| {
        Producer::from_sections(
            Arc::new(crate::test_catalogs::english()),
            sections("Laptop"),
            "/bin/false".into(),
            cx,
        )
    });
    let frame = |cx: &mut gpui::VisualTestContext, ms| {
        cx.advance_clock(std::time::Duration::from_millis(ms));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
            let p = producer.read(cx);
            let laid = p.laid.borrow();
            let tailnet = laid.headers[1].rect.y;
            for row in &laid.rows {
                assert_eq!(row.label, p.entry_at(row.index).unwrap().label);
            }
            tailnet
        })
    };
    let toggle = |cx: &mut gpui::VisualTestContext| {
        producer.update(cx, |p, cx| p.toggle_heading(0, cx));
    };
    cx.update(|_, cx| cx.set_reduce_motion(false));
    let expanded = frame(&mut cx, 0);
    toggle(&mut cx);
    let middle = frame(&mut cx, 45);
    assert!(middle < expanded);
    producer.read_with(&cx, |p, _| {
        let laid = p.laid.borrow();
        assert_eq!(laid.rows.len(), 1, "closing rows cannot be clicked");
        assert_eq!(laid.rows[0].label, "Laptop");
    });
    toggle(&mut cx);
    assert_eq!(
        frame(&mut cx, 0),
        middle,
        "reversal starts where the last frame stopped"
    );
    assert_eq!(frame(&mut cx, 180), expanded);
    toggle(&mut cx);
    let closed = frame(&mut cx, 180);
    assert!(closed < middle);
    toggle(&mut cx);
    let opening = frame(&mut cx, 45);
    assert!(closed < opening && opening < expanded);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    assert_eq!(frame(&mut cx, 0), expanded);
    toggle(&mut cx);
    assert_eq!(frame(&mut cx, 0), closed);
}

#[gpui::test]
fn rail_headings_hide_rows_independently_and_restore_fresh_contents(cx: &mut TestAppContext) {
    let (producer, mut cx) = cx.add_window_view(|_, cx| {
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
            window.draw(cx);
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
    click(0, &mut cx);
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    let plus = producer.read_with(&cx, |p, _| {
        let laid = p.laid.borrow();
        let add = laid.headers[0].add.unwrap();
        point(px(add.x + add.width / 2.), px(add.y + add.height / 2.))
    });
    cx.simulate_mouse_down(plus, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(plus, MouseButton::Left, Modifiers::none());
    producer.read_with(&cx, |p, _| {
        assert_eq!(p.model.borrow().add_presses, 1);
        assert_eq!(p.count(), 1);
        assert_eq!(p.entry_at(0).unwrap().label, "Laptop");
    });
    click(1, &mut cx);
    producer.update(&mut cx, |p, cx| {
        assert_eq!(p.count(), 0);
        p.replace_sections(sections("Desktop"), cx);
        assert_eq!(p.count(), 0);
        assert!(p.drain_events().is_empty());
    });
    click(1, &mut cx);
    producer.read_with(&cx, |p, _| {
        assert_eq!(p.count(), 1);
        assert_eq!(p.entry_at(0).unwrap().label, "Desktop");
    });
    click(0, &mut cx);
    producer.update(&mut cx, |p, cx| {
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
