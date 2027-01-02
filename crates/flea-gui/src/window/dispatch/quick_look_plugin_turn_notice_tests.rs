use super::*;
use std::time::Duration;

const NOTICE: &str = "pv1-turn-error:Preview action failed.";
const FINAL_LINE: &str = "037  Willow bank  Final marker line";

fn set_viewport_body_14(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
) {
    cx.simulate_resize(size(px(1280.), px(800.)));
    shell.update(cx, |shell, cx| {
        let patch = jsondoc::parse(r#"{"display":{"textSize":{"mode":14}}}"#).unwrap();
        shell.launch.settings.data =
            flea::uistate::patched(&shell.launch.settings.data, &patch).expect("body 14 setting");
        shell.sync_font_settings(cx);
        assert_eq!(shell.active_typeface().body, px(14.));
    });
}

fn thirty_seven_lines() -> String {
    let mut lines: Vec<String> = (1..=36)
        .map(|n| format!("{n:03}  North shore  Water sample and shoreline note"))
        .collect();
    lines.push(FINAL_LINE.into());
    let text = lines.join("\n");
    assert!(!text.ends_with('\n'));
    text
}

fn text_reply_37() -> String {
    let text = jsondoc::render_compact(&Json::Str(thirty_seven_lines()));
    format!(r#"{{"op":"preview","text":{text},"pages":3}}"#)
}

fn bottom_edge_png(path: &Path) {
    let mut img = image::RgbaImage::from_pixel(800, 1600, image::Rgba([36, 72, 108, 255]));
    for y in 1560..1600 {
        for x in 0..800 {
            img.put_pixel(x, y, image::Rgba([255, 196, 0, 255]));
        }
    }
    img.save(path).unwrap();
}

fn tall_png_reply(path: &Path, pages: u32) -> String {
    let path = jsondoc::render_compact(&Json::Str(path.to_str().unwrap().to_owned()));
    format!(r#"{{"op":"preview","png":{path},"width":800,"height":1600,"pages":{pages}}}"#)
}

fn advance(rig: &mut Rig, ms: u64) {
    rig.cx.advance_clock(Duration::from_millis(ms));
    draw(&mut rig.cx);
}

fn is_expanded(rig: &Rig) -> bool {
    rig.shell.read_with(&rig.cx, |shell, cx| {
        shell
            .quick_look
            .as_ref()
            .is_some_and(|host| host.view.read(cx).is_expanded())
    })
}

fn open_expanded_37(cx: &mut TestAppContext) -> Rig {
    let mut rig = Rig::with_setup(cx, "text", set_viewport_body_14);
    let initial = rig.ask(0, "/files/a.torrent");
    rig.answer(&initial, &text_reply_37());
    rig.key("e");
    assert!(is_expanded(&rig));
    rig.key("tab");
    rig.assert_focus(Hit::Strip(1));
    rig
}

fn fail_page_two_text(rig: &mut Rig) {
    rig.key("enter");
    let refused = rig.ask(1, "/files/a.torrent");
    rig.answer(&refused, r#"{"op":"error","message":"broken page"}"#);
}

#[gpui::test]
fn quick_look_plugin_pages_expanded_turn_error_expires_and_restores_line_37(
    cx: &mut TestAppContext,
) {
    let mut rig = open_expanded_37(cx);
    let doc = bounds(&mut rig, "pv1-doc");
    let (metrics_top, row_height, frame_h, lines_total, top, offset) =
        rig.code().read_with(&rig.cx, |code, _| {
            (
                code.metrics.top,
                code.metrics.row,
                code.frame.1,
                code.lines.total,
                code.top,
                code.offset,
            )
        });
    assert_eq!((lines_total, top, offset), (37, 0, 0.));
    assert!(
        frame_h >= 37. * row_height,
        "37 lines fit without scrolling: frame_h={frame_h} row={row_height}"
    );
    let line_37_bottom = doc.origin.y + px(metrics_top + 37. * row_height);

    fail_page_two_text(&mut rig);
    let card = bounds(&mut rig, "pv1-card");
    let message = bounds(&mut rig, NOTICE);
    assert_eq!(message.intersect(&card), message);
    assert!(
        message.top() < line_37_bottom,
        "notice {message:?} should overlap line 037 ending at {line_37_bottom:?}"
    );
    assert_eq!(counter(&rig).as_deref(), Some("1 / 3"));
    assert_eq!(scroll_y(&mut rig), 0.);
    rig.assert_focus(Hit::Strip(1));

    advance(&mut rig, 3_900);
    assert!(
        rig.cx.debug_bounds(NOTICE).is_some(),
        "notice stays visible until 4s elapse"
    );

    advance(&mut rig, 200);
    assert!(
        rig.cx.debug_bounds(NOTICE).is_none(),
        "expanded turn error must expire after 4s so line 037 is unobstructed"
    );
    assert_eq!(counter(&rig).as_deref(), Some("1 / 3"));
    assert_eq!(scroll_y(&mut rig), 0.);
    rig.assert_focus(Hit::Strip(1));
    assert_eq!(
        rig.code()
            .read_with(&rig.cx, |code, _| code.lines.plain_lines().last().cloned())
            .as_deref(),
        Some(FINAL_LINE)
    );
}

#[gpui::test]
fn quick_look_plugin_pages_expanded_turn_error_expires_over_bottom_edge_png(
    cx: &mut TestAppContext,
) {
    let fixture = crate::dirwake::tests::scratch("plugin-expanded-png-expiry");
    let good = fixture.path().join("bottom-marker.png");
    let bad = fixture.path().join("bad.png");
    bottom_edge_png(&good);
    std::fs::write(&bad, b"unreadable PNG").unwrap();

    let mut rig = Rig::with_setup(cx, "png", set_viewport_body_14);
    let initial = rig.ask(0, "/files/a.torrent");
    rig.answer(&initial, &tall_png_reply(&good, 3));
    rig.key("e");
    assert!(is_expanded(&rig));
    rig.key("tab");
    rig.assert_focus(Hit::Strip(1));
    let first_pixels = pixels(&rig).unwrap();
    let picture = bounds(&mut rig, "pv1-picture");

    rig.key("enter");
    let refused = rig.ask(1, "/files/a.torrent");
    rig.answer(&refused, &tall_png_reply(&bad, 3));
    let card = bounds(&mut rig, "pv1-card");
    let message = bounds(&mut rig, NOTICE);
    assert_eq!(message.intersect(&card), message);
    assert!(
        message.top() < picture.bottom(),
        "notice {message:?} should overlap bottom-edge PNG ending at {:?}",
        picture.bottom()
    );
    assert!(pixels(&rig).is_some_and(|after| Arc::ptr_eq(&first_pixels, &after)));
    assert_eq!(counter(&rig).as_deref(), Some("1 / 3"));
    rig.assert_focus(Hit::Strip(1));

    advance(&mut rig, 3_900);
    assert!(rig.cx.debug_bounds(NOTICE).is_some());

    advance(&mut rig, 200);
    assert!(
        rig.cx.debug_bounds(NOTICE).is_none(),
        "expanded turn error must expire after 4s so the bottom-edge PNG is unobstructed"
    );
    assert_eq!(bounds(&mut rig, "pv1-picture"), picture);
    assert!(pixels(&rig).is_some_and(|after| Arc::ptr_eq(&first_pixels, &after)));
    assert_eq!(counter(&rig).as_deref(), Some("1 / 3"));
    rig.assert_focus(Hit::Strip(1));
}

#[gpui::test]
fn quick_look_plugin_pages_expanded_turn_error_clears_on_collapse_toggle(cx: &mut TestAppContext) {
    let mut rig = open_expanded_37(cx);
    fail_page_two_text(&mut rig);
    assert!(rig.cx.debug_bounds(NOTICE).is_some());

    rig.key("e");
    assert!(!is_expanded(&rig));
    assert!(rig.cx.debug_bounds(NOTICE).is_none());

    rig.key("e");
    assert!(is_expanded(&rig));
    assert!(
        rig.cx.debug_bounds(NOTICE).is_none(),
        "re-expanding after collapse must never resurrect an old turn failure"
    );
    assert_eq!(counter(&rig).as_deref(), Some("1 / 3"));
    assert_eq!(scroll_y(&mut rig), 0.);

    advance(&mut rig, 4_100);
    assert!(rig.cx.debug_bounds(NOTICE).is_none());
}

#[gpui::test]
fn quick_look_plugin_pages_expanded_turn_error_restarts_timer_on_second_failure(
    cx: &mut TestAppContext,
) {
    let mut rig = open_expanded_37(cx);
    fail_page_two_text(&mut rig);
    assert!(rig.cx.debug_bounds(NOTICE).is_some());

    advance(&mut rig, 2_500);
    assert!(rig.cx.debug_bounds(NOTICE).is_some());

    fail_page_two_text(&mut rig);
    assert!(rig.cx.debug_bounds(NOTICE).is_some());
    rig.assert_focus(Hit::Strip(1));

    // Past 4s from the first error, only 2s from the second.
    advance(&mut rig, 2_000);
    assert!(
        rig.cx.debug_bounds(NOTICE).is_some(),
        "first timer must be canceled when a newer error restarts the 4s window"
    );

    advance(&mut rig, 1_900);
    assert!(rig.cx.debug_bounds(NOTICE).is_some());

    advance(&mut rig, 200);
    assert!(
        rig.cx.debug_bounds(NOTICE).is_none(),
        "second error must expire cleanly after its own 4s lifetime"
    );
    assert_eq!(counter(&rig).as_deref(), Some("1 / 3"));
    assert_eq!(scroll_y(&mut rig), 0.);
    rig.assert_focus(Hit::Strip(1));
}

#[gpui::test]
fn quick_look_plugin_pages_backend_loss_clears_paging_and_restores_error_card_keys(
    cx: &mut TestAppContext,
) {
    let mut rig = open_expanded_37(cx);
    fail_page_two_text(&mut rig);
    assert!(rig.cx.debug_bounds(NOTICE).is_some());
    assert!(rig.shell.read_with(&rig.cx, |shell, cx| {
        shell
            .quick_look
            .as_ref()
            .is_some_and(|host| host.view.read(cx).has_plugin_turn_failure())
    }));

    // Start an in-flight page turn while paging and the turn failure notice are active.
    rig.key("enter");
    let in_flight = rig.ask(1, "/files/a.torrent");
    assert!(rig.shell.read_with(&rig.cx, |shell, _| {
        shell
            .quick_look
            .as_ref()
            .is_some_and(|host| host.previewer_has_paging() && host.previewer_in_flight())
    }));

    rig.cx.update(|window, cx| {
        rig.shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                BackendEvent::Failed(crate::backend::Failure {
                    key: "window.backend_eof",
                    detail: String::new(),
                }),
                window,
                cx,
            );
        });
    });
    draw(&mut rig.cx);

    assert!(matches!(
        body(&rig.shell, &mut rig.cx),
        Some(Body::CannotShow { error: true, .. })
    ));
    assert!(
        rig.cx.debug_bounds(NOTICE).is_none(),
        "quick_look_lost must clear the expanded turn failure notice"
    );
    assert!(
        rig.cx.debug_bounds("pv1-counter").is_none(),
        "quick_look_lost must clear the plugin pager counter"
    );
    assert!(
        rig.shell.read_with(&rig.cx, |shell, cx| {
            let host = shell.quick_look.as_ref().unwrap();
            !host.previewer_has_paging()
                && !host.previewer_in_flight()
                && !host.view.read(cx).has_plugin_turn_failure()
        }),
        "quick_look_lost must clear host.previewer paging/in_flight and plugin_turn_failure"
    );

    // A late answer for the canceled page turn must not revive paging or overwrite the error card.
    rig.answer(&in_flight, r#"{"op":"preview","text":"Stale","pages":3}"#);
    assert!(matches!(
        body(&rig.shell, &mut rig.cx),
        Some(Body::CannotShow { error: true, .. })
    ));
    assert!(rig.shell.read_with(&rig.cx, |shell, _| {
        let host = shell.quick_look.as_ref().unwrap();
        !host.previewer_has_paging() && !host.previewer_in_flight()
    }));

    // Tab walks Open With and Close rather than trapping focus in undrawn pager controls.
    rig.key("tab");
    rig.assert_focus(Hit::OpenWith);
    rig.key("tab");
    rig.assert_focus(Hit::Close);

    // Restore the pane listing while the error card remains open; Right/Left navigate files.
    let mime = "application-x-bittorrent";
    land(
        &rig.shell,
        &mut rig.cx,
        "/files",
        vec![file("a.torrent", mime), file("b.torrent", mime)],
        2,
    );
    set_cursor(&rig.shell, &mut rig.cx, 0);

    rig.key("right");
    let cursor = |rig: &Rig| {
        rig.shell.read_with(&rig.cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().pane.cursor
        })
    };
    assert_eq!(
        cursor(&rig),
        1,
        "Right must navigate to the neighboring file after quick_look_lost"
    );
    let next_file = rig.ask(0, "/files/b.torrent");
    rig.answer(
        &next_file,
        r#"{"op":"preview","text":"Second file","pages":1}"#,
    );
    rig.assert_text("Second file");

    rig.key("left");
    assert_eq!(
        cursor(&rig),
        0,
        "Left must navigate back to the previous file after quick_look_lost"
    );
    let prev_file = rig.ask(0, "/files/a.torrent");
    rig.answer(
        &prev_file,
        r#"{"op":"preview","text":"First file","pages":1}"#,
    );
    rig.assert_text("First file");
}
