//! A real tag rail press opens the search session the query reader reports.
use super::*;

#[gpui::test]
fn pb_tags_rail_click_opens_tag_query(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(false, cx);
    let mut tag = row("Red", "");
    tag.group = Group::Tag;
    tag.kind = Kind::Tag;
    tag.tag = Some("Red");
    rows(&shell, vec![tag], &mut cx);
    let centre = producer(&shell, &mut cx).read_with(&cx, |producer, _| {
        let laid = producer.laid.borrow();
        let row = laid.row(0).expect("the tag row is drawn");
        point(
            px(row.rect.x + row.rect.width / 2.),
            px(row.rect.y + row.rect.height / 2.),
        )
    });
    cx.simulate_mouse_move(centre, None, Modifiers::none());
    cx.simulate_mouse_down(centre, MouseButton::Left, Modifiers::none());
    frame(&mut cx);
    let reply = ipc(&shell, "keyDeliveryState", &[], &mut cx);
    let state = flea::jsondoc::parse(reply.stdout.trim()).expect("search session JSON");
    assert_eq!(
        state
            .get("searchQuery")
            .and_then(flea::jsondoc::Json::as_str),
        Some("tag:Red")
    );
    assert_eq!(ipc(&shell, "focusView", &[], &mut cx).stdout.trim(), "list");
}

#[gpui::test]
fn pb_tags_rail_missing_colour_paints_the_theme_tag_square(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(false, cx);
    let theme = crate::palette::Theme::from_text(
        "background = '#202326'\nforeground = '#fcfcfc'\nred = '#da4453'",
    );
    let orange = theme.tag_menu_inks[1];
    assert_ne!(orange, theme.foreground);
    cx.update(|_, cx| cx.set_global(theme));
    let mut tag = row("Orange", "");
    tag.group = Group::Tag;
    tag.kind = Kind::Tag;
    tag.tag = Some("Orange");
    rows(&shell, vec![tag], &mut cx);
    producer(&shell, &mut cx).update(&mut cx, |producer, cx| {
        Rc::make_mut(&mut producer.model.borrow_mut().sections)[0].rows[0].mark =
            crate::g2::rail_places::content::RowMark::Tag(
                crate::g2::rail_places::content::TagMark {
                    fill: None,
                    index: 1,
                    digit: "2",
                    fallback: true,
                },
            );
        cx.notify();
    });
    frame(&mut cx);
    cx.update(|window, _| {
        let scale = window.scale_factor();
        assert!(
            window.painted_quads().iter().any(|quad| {
                (quad.bounds.size.width.as_f32() - 14. * scale).abs() < 0.1
                    && (quad.bounds.size.height.as_f32() - 14. * scale).abs() < 0.1
                    && quad.background.as_solid() == Some(orange)
                    && (quad.corner_radii.top_left.as_f32() - 7. * scale).abs() < 0.1
            }),
            "a missing desktop palette role paints the canonical Orange mark, round"
        );
    });
}

/// EY-493: the TAGS rail row the producer builds paints its square in the theme's own tag colour, as the listing row does.
#[gpui::test]
fn fixchrome_ey493_rail_tag_square_paints_the_tag_colour(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(false, cx);
    for theme in [
        crate::palette::Theme::default(),
        crate::palette::Theme::from_text(crate::window::fixchrome_tests::LATTE),
    ] {
        cx.update(|_, cx| cx.set_global(theme));
        let mut tag = row("Red", "");
        tag.group = Group::Tag;
        tag.kind = Kind::Tag;
        tag.tag = Some("Red");
        rows(&shell, vec![tag], &mut cx);
        frame(&mut cx);
        let rect = producer(&shell, &mut cx).read_with(&cx, |producer, _| {
            producer
                .laid
                .borrow()
                .row(0)
                .expect("the tag row is drawn")
                .rect
        });
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let squares: Vec<_> = window
                .painted_quads()
                .iter()
                .filter(|quad| {
                    let (x, y) = (
                        quad.bounds.origin.x.as_f32() / scale,
                        quad.bounds.origin.y.as_f32() / scale,
                    );
                    (quad.bounds.size.width.as_f32() - 14. * scale).abs() < 0.1
                        && (quad.bounds.size.height.as_f32() - 14. * scale).abs() < 0.1
                        && x >= rect.x
                        && x < rect.x + rect.width
                        && y >= rect.y
                        && y < rect.y + rect.height
                })
                .filter_map(|quad| quad.background.as_solid())
                .collect();
            assert!(
                squares.contains(&theme.tag_menu_inks[0]),
                "the rail Red square is the theme's Red: {squares:?}"
            );
            assert!(
                !squares.contains(&theme.foreground),
                "no rail tag square in the text ink: {squares:?} in {rect:?}, Red {:?}, ink {:?}",
                theme.tag_menu_inks[0],
                theme.foreground
            );
        });
    }
}
