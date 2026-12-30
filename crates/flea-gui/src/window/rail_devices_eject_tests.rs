//! SidebarRow.qml's eject mark: only Eject.releasable rows trade their mount square for it, and its hit box lifts the ink.
use super::*;

fn row_grounds(
    producer: &Entity<Producer>,
    index: usize,
    cx: &mut VisualTestContext,
) -> (Vec<gpui::Background>, crate::list::Palette) {
    let (rect, palette) = producer.read_with(cx, |producer, _| {
        let laid = producer.laid.borrow();
        (laid.row(index).unwrap().rect, laid.palette.unwrap())
    });
    // Rail grounds stop short of the divider hair, which Metrics fixes at one pixel.
    let hairline =
        crate::list::Metrics::for_typeface(&crate::list::Typeface::omarchy_default()).hairline;
    let grounds = cx.update(|window, _| {
        let bounds = gpui::Bounds::new(
            gpui::point(gpui::px(rect.x), gpui::px(rect.y)),
            gpui::size(gpui::px(rect.width - hairline), gpui::px(rect.height)),
        )
        .scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.bounds == bounds)
            .map(|quad| quad.background)
            .collect()
    });
    (grounds, palette)
}

#[gpui::test]
fn rail_devices_eject_keyboard_focus_marks_the_target_inside_the_cursor_row(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        cx.set_global(crate::palette::Theme::from_text(
            "background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'\ndark_background='#150d0a'",
        ));
    });
    let (shell, service, mut cx) = open("{}", cx);
    ready(&service, &mut cx);
    let producer = producer(&shell, &mut cx);
    let index = producer.read_with(&cx, |producer, _| {
        producer
            .laid
            .borrow()
            .rows
            .iter()
            .find(|row| row.label == "Archive")
            .unwrap()
            .index
    });
    cx.update(|window, _| window.activate_window());
    shell.update(&mut cx, |shell, cx| shell.rail_focus(true, cx));
    producer.update(&mut cx, |producer, cx| producer.set_cursor(index, cx));
    frame(&mut cx);
    let lit = producer.read_with(&cx, |producer, _| producer.model.borrow().lit);

    for (key, mark_focused) in [
        ("", false),
        ("right", true),
        ("left", false),
        ("right", true),
        ("escape", false),
    ] {
        if !key.is_empty() {
            cx.simulate_keystrokes(key);
            frame(&mut cx);
        }
        producer.read_with(&cx, |producer, _| {
            let model = producer.model.borrow();
            assert_eq!(model.mark_focused, mark_focused, "after {key:?}");
            assert_eq!(model.cursor, Some(index), "mark focus keeps the cursor row");
            assert_eq!(model.lit, lit, "mark focus keeps the current place");
            assert!(model.focused && !model.pointer_focus);
        });
        let (grounds, palette) = row_grounds(&producer, index, &mut cx);
        assert_ne!(
            palette.accent, palette.foreground,
            "the fixture distinguishes cursor grounds"
        );
        let expected = palette.controls.fg.opacity(crate::controls::CURSOR);
        assert_eq!(grounds, [gpui::Background::from(expected)], "after {key:?}");
        let hit = producer.read_with(&cx, |producer, _| {
            producer
                .laid
                .borrow()
                .row(index)
                .unwrap()
                .eject_hit()
                .unwrap()
        });
        let framed = cx.update(|window, _| {
            let bounds = gpui::Bounds::new(
                gpui::point(gpui::px(hit.x), gpui::px(hit.y)),
                gpui::size(gpui::px(hit.width), gpui::px(hit.height)),
            )
            .scale(window.scale_factor());
            window.painted_quads().iter().any(|quad| {
                quad.bounds == bounds && quad.background.as_solid() == Some(palette.controls.focus)
            })
        });
        assert_eq!(
            framed, mark_focused,
            "the local eject tint follows mark focus"
        );
    }
}

#[gpui::test]
fn rail_user_keys_yield_to_the_focused_eject_mark(cx: &mut TestAppContext) {
    use flea::keys::user::{parse, Verdict};

    cx.update(|cx| cx.set_global(crate::state::constructor_fixture::NoSettingsWorker));
    let (shell, service, mut cx) = open(r#"{"places":{"rail":"shown"}}"#, cx);
    ready(&service, &mut cx);
    let producer = producer(&shell, &mut cx);
    let index = producer.read_with(&cx, |producer, _| {
        producer
            .entries()
            .iter()
            .position(|row| row.label == "Archive" && row.releasable)
            .expect("the fixture has a releasable row")
    });
    shell.update_in(&mut cx, |shell, window, cx| {
        crate::window::user_keys::test_fixture::seed(shell, cx);
        shell.user_keys.facts.keys = parse("[[shift]]\nkey = \"Return\"\naction = \"sidebar\"\n");
        shell.user_keys_changed(window, cx);
        assert_eq!(
            shell.user_keys.facts.current_verdicts("default").unwrap(),
            &[Verdict::Live]
        );
        shell.rail_focus(true, cx);
    });
    producer.update(&mut cx, |producer, cx| producer.set_cursor(index, cx));
    frame(&mut cx);
    let mode = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            shell.rail.as_ref().unwrap().host.read(cx).rail.mode()
        })
    };
    assert_eq!(mode(&mut cx), Mode::Docked);
    cx.simulate_keystrokes("right");
    frame(&mut cx);
    assert!(producer.read_with(&cx, |p, _| p.model.borrow().mark_focused));

    cx.simulate_keystrokes("shift-enter");
    frame(&mut cx);
    assert!(service.jobs.borrow().iter().any(|(argv, _, _)| {
        argv.iter()
            .map(String::as_str)
            .eq(["gio", "mount", "-e", "/media/archive"])
    }));
    assert_eq!(mode(&mut cx), Mode::Docked);
    assert!(!producer.read_with(&cx, |p, _| p.model.borrow().mark_focused));

    let before = service.jobs.borrow().len();
    cx.simulate_keystrokes("shift-enter");
    frame(&mut cx);
    assert_eq!(mode(&mut cx), Mode::Hidden);
    assert_eq!(service.jobs.borrow().len(), before);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn rail_devices_releasable_rows_draw_the_eject_mark_in_the_square_slot(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = open("{}", cx);
    ready(&service, &mut cx);
    let producer = producer(&shell, &mut cx);
    let slots = producer.read_with(&cx, |producer, _| {
        producer
            .laid
            .borrow()
            .rows
            .iter()
            .filter(|row| row.indicator_visible)
            .map(|row| (row.label.clone(), row.eject))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        slots,
        [
            ("Archive".to_string(), true),
            ("Backup".to_string(), false),
            ("Photos".to_string(), false),
            ("Pixel 8".to_string(), true),
        ],
        "a mounted removable volume and a mounted phone release; unmounted rows keep the square and the machine row has no slot"
    );
    let (index, hit) = producer.read_with(&cx, |producer, _| {
        let laid = producer.laid.borrow();
        let row = laid.rows.iter().find(|row| row.label == "Archive").unwrap();
        (row.index, row.eject_hit().unwrap())
    });
    assert!(
        hit.width >= 24. && hit.height >= 24.,
        "the hit box keeps the WCAG floor"
    );
    cx.simulate_mouse_move(
        gpui::point(
            gpui::px(hit.x + hit.width / 2.),
            gpui::px(hit.y + hit.height / 2.),
        ),
        None,
        gpui::Modifiers::none(),
    );
    frame(&mut cx);
    assert_eq!(
        producer.read_with(&cx, |producer, _| producer.model.borrow().mark_hovered),
        Some(index),
        "the pointer on the mark lifts its ink to the foreground"
    );
    let (grounds, _) = row_grounds(&producer, index, &mut cx);
    assert_eq!(
        grounds,
        [],
        "unticked Highlight on hover: the row draws nothing while the mark lifts"
    );
    cx.update(|_, cx| cx.set_global(crate::list::hover_wash::HoverWash(true)));
    frame(&mut cx);
    let (grounds, palette) = row_grounds(&producer, index, &mut cx);
    assert_eq!(
        grounds,
        [gpui::Background::from(
            palette.foreground.opacity(crate::list::HOVER)
        )],
        "hovering the eject mark keeps the row's hover wash"
    );
    cx.simulate_mouse_move(
        gpui::point(gpui::px(hit.x - 40.), gpui::px(hit.y + hit.height / 2.)),
        None,
        gpui::Modifiers::none(),
    );
    frame(&mut cx);
    assert_eq!(
        producer.read_with(&cx, |producer, _| producer.model.borrow().mark_hovered),
        None,
        "off the mark the ink returns to the muted frame"
    );
    assert_eq!(
        row_grounds(&producer, index, &mut cx).0,
        grounds,
        "row hover stays unchanged off the mark"
    );
}
