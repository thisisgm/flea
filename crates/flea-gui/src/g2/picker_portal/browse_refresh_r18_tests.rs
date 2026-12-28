//! Round 18 final polish: List reveal clamp, refresh reveal, programmatic scroll and Frame-1 overlay.
use super::*;
use crate::g2::quick_look_overlay::scroller::overlay::Owner;
use gpui::{size, Modifiers, TestAppContext};

fn drawn_frame(picker: &Picker, cx: &gpui::App) -> Vec<(usize, bool)> {
    let view = picker.browse.listing.read(cx);
    if view.view_mode() == "grid" {
        view.grid_state()
            .borrow()
            .drawn()
            .iter()
            .map(|tile| (tile.listing, tile.cursor))
            .collect()
    } else {
        view.list_state()
            .borrow()
            .visible()
            .iter()
            .map(|row| (row.index, row.state.cursor))
            .collect()
    }
}

fn switch_frame(
    f: &mut Fixture,
    mode: &str,
    act: impl FnOnce(&mut Picker, &mut gpui::Context<Picker>),
) -> Vec<(usize, bool)> {
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| {
            picker.user_set_view(mode, cx);
            act(picker, cx);
        });
        window.refresh();
        window.draw(cx).clear(cx);
        drawn_frame(picker.read(cx), cx)
    })
}

fn next_frame(f: &mut Fixture) -> Vec<(usize, bool)> {
    f.cx.run_until_parked();
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        drawn_frame(picker.read(cx), cx)
    })
}

fn frame_in_place(f: &mut Fixture) -> Vec<(usize, bool)> {
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        drawn_frame(picker.read(cx), cx)
    })
}

fn list_frame(f: &mut Fixture) -> (Vec<usize>, Vec<usize>, f32, f32, f32) {
    f.update(|picker, cx| {
        let view = picker.browse.listing.read(cx);
        let state = view.list_state();
        let state = state.borrow();
        let rows = state.visible();
        (
            rows.iter().map(|row| row.index).collect(),
            rows.iter()
                .filter_map(|row| row.state.cursor.then_some(row.index))
                .collect(),
            state.drawn.scroll_y,
            state.file_metrics().row,
            f32::from(state.drawn.bounds.size.height),
        )
    })
}

fn cursor_indices(frame: &[(usize, bool)]) -> Vec<usize> {
    frame
        .iter()
        .filter_map(|&(index, cursor)| cursor.then_some(index))
        .collect()
}

fn grid_to_list_case(
    cx: &mut TestAppContext,
    count: usize,
    width: f32,
    height: f32,
    filtered: bool,
) {
    let mut names: Vec<_> = (0..count).map(|i| format!("file-{i:02}.txt")).collect();
    if filtered {
        for (i, name) in names.iter_mut().enumerate().skip(count - 2) {
            *name = format!("other-{i:02}.txt");
        }
    }
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    snapshot(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(width), px(height)));
    let hits: Vec<usize> = if filtered {
        (0..count - 2).collect()
    } else {
        (0..count).collect()
    };
    if filtered {
        begin(&mut f, "file-");
        filter_rows(&mut f, "file-", count, &hits, 1);
    }
    draw(&mut f);
    f.update(|picker, cx| {
        picker.user_set_view("grid", cx);
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
        });
    });
    draw(&mut f);
    let target = *hits.last().unwrap();
    f.update(|picker, cx| picker.move_cursor(target, cx));
    draw(&mut f);
    let first = switch_frame(&mut f, "list", |_, _| {});
    let (indices, cursor, drawn_scroll, row, body) = list_frame(&mut f);
    let max = (hits.len() as f32 * row - body).max(0.);
    let first_index = (max / row).floor() as usize;
    let expected = &hits[first_index..];
    assert_eq!(indices, expected, "first frame fills the last List page");
    assert!(indices.len() > 2, "not only the final file: {indices:?}");
    assert_eq!(cursor_indices(&first), [target]);
    assert_eq!(cursor, [target]);
    assert!((drawn_scroll - max).abs() < 0.01, "drawn scroll clamps");
    f.cx.run_until_parked();
    assert!(
        (scroll(&mut f) - max).abs() < 0.01,
        "settled Frame 1 scroll"
    );
    let second = next_frame(&mut f);
    let (indices2, _, drawn_scroll2, _, _) = list_frame(&mut f);
    assert_eq!(indices2, expected, "Frame 2 keeps the last List page");
    assert_eq!(second, first);
    assert!((drawn_scroll2 - max).abs() < 0.01, "Frame 2 drawn scroll");
    f.cx.run_until_parked();
    assert!(
        (scroll(&mut f) - max).abs() < 0.01,
        "settled Frame 2 scroll"
    );
}

#[gpui::test]
fn r18_grid_to_list_at_end_clamps_to_last_page_desktop_and_compact(cx: &mut TestAppContext) {
    grid_to_list_case(cx, 50, 1280., 800., false);
    grid_to_list_case(cx, 50, 1280., 800., true);
    grid_to_list_case(cx, 20, 560., 720., false);
    grid_to_list_case(cx, 20, 560., 720., true);
}

fn watch_refresh_before_first_frame(cx: &mut TestAppContext, start_grid: bool, insert: bool) {
    let mut names: Vec<_> = (0..120).map(|i| format!("file-{i:03}.txt")).collect();
    let target = 40usize;
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    snapshot(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    if start_grid {
        f.update(|picker, cx| {
            picker.user_set_view("grid", cx);
            picker.browse.listing.update(cx, |view, _| {
                view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
            });
        });
    }
    draw(&mut f);
    f.update(|picker, cx| picker.move_cursor(target, cx));
    draw(&mut f);
    let mode = if start_grid { "list" } else { "grid" };
    let first = switch_frame(&mut f, mode, |picker, cx| picker.refresh_folder(cx));
    assert_eq!(cursor_indices(&first), [target], "Frame 1 shows focus");
    f.cx.run_until_parked();
    if insert {
        names.insert(0, "added.txt".into());
    }
    let landed = if insert { target + 1 } else { target };
    snapshot(&mut f, &names, 2);
    located(&mut f, &names[landed], landed as i64);
    let frame = frame_in_place(&mut f);
    assert_eq!(cursor_indices(&frame), [landed], "refresh lands on focus");
    let next = next_frame(&mut f);
    assert_eq!(
        cursor_indices(&next),
        [landed],
        "settled focus stays visible"
    );
}

#[gpui::test]
fn r18_watch_refresh_before_first_switched_frame_keeps_reveal(cx: &mut TestAppContext) {
    for (start_grid, insert) in [(false, false), (false, true), (true, false), (true, true)] {
        watch_refresh_before_first_frame(cx, start_grid, insert);
    }
}

#[gpui::test]
fn r18_programmatic_list_reveal_does_not_mark_user_scroll(cx: &mut TestAppContext) {
    let names: Vec<_> = (0..200).map(|i| format!("file-{i:03}.txt")).collect();
    let hits: Vec<usize> = (0..200).step_by(2).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    snapshot(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    draw(&mut f);
    begin(&mut f, "file");
    let before = f.update(|picker, cx| picker.browse.listing.read(cx).scroll_revision());
    f.update(|picker, cx| picker.move_cursor(110, cx));
    let after = f.update(|picker, cx| picker.browse.listing.read(cx).scroll_revision());
    assert_eq!(
        after, before,
        "programmatic List reveal is not a user scroll"
    );
    changed(&mut f);
    snapshot(&mut f, &names, 2);
    located(&mut f, &names[110], 110);
    filter_rows(&mut f, "file", 200, &hits, 2);
    let frame = frame_in_place(&mut f);
    assert_eq!(
        cursor_indices(&frame),
        [110],
        "filter highlight stays visible"
    );
    assert!(
        f.update(|picker, cx| picker
            .browse
            .listing
            .read(cx)
            .visible_cursor_offset()
            .is_some()),
        "highlight is inside the viewport"
    );
}

fn hover_repeat(cx: &mut TestAppContext) {
    let names: Vec<_> = (0..300).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    snapshot(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    f.update(|picker, cx| {
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
        });
    });
    draw(&mut f);
    f.update(|picker, cx| picker.move_cursor(150, cx));
    draw(&mut f);
    f.update(|picker, cx| {
        picker
            .browse
            .listing
            .update(cx, |view, _| view.set_scroll(0.));
    });
    draw(&mut f);
    let lane = f.update(|picker, cx| {
        picker
            .browse
            .listing
            .update(cx, |view, _| view.overlay().vertical_lane().unwrap().bounds)
    });
    f.cx.simulate_mouse_move(lane.center(), None, Modifiers::none());
    draw(&mut f);
    let first = switch_frame(&mut f, "grid", |_, _| {});
    assert_eq!(cursor_indices(&first), [150]);
    let (body_scroll, content) = f.update(|picker, cx| {
        let view = picker.browse.listing.read(cx);
        let scroll = view.grid_state().borrow().scroll;
        let content = view
            .grid_view()
            .layout(crate::grid::Shown::All(view.listing().total()))
            .extent();
        (scroll, content)
    });
    let bar = f.update(|picker, cx| {
        picker.browse.listing.update(cx, |view, _| {
            view.overlay().painted_lane().expect("hovered scrollbar")
        })
    });
    assert!(bar.hovered, "scrollbar lane stays hovered");
    let viewport = f64::from(f32::from(bar.lane.size.height));
    let expected = f64::from(f32::from(bar.lane.top()))
        + flea::ui_logic_preview_core::scroll::handle_offset(
            f64::from(body_scroll),
            f64::from(content),
            viewport,
            viewport,
        );
    assert!(
        (f64::from(f32::from(bar.knob.top())) - expected).abs() < 1.,
        "Frame-1 hovered knob matches the body scroll"
    );
    f.cx.run_until_parked();
    let mut mode = "grid";
    for round in 0..21 {
        let next = if mode == "grid" { "list" } else { "grid" };
        let frame = switch_frame(&mut f, next, |_, _| {});
        assert_eq!(cursor_indices(&frame), [150], "round {round} focus");
        assert!(
            !f.update(|picker, cx| picker.browse.listing.read(cx).bar_shown()),
            "round {round} programmatic switch wakes no knob"
        );
        f.cx.run_until_parked();
        mode = next;
    }
}

fn list_fade(cx: &mut TestAppContext) {
    let names: Vec<_> = (0..50).map(|i| format!("file-{i:02}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    snapshot(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(807.)));
    f.update(|picker, cx| {
        picker.user_set_view("grid", cx);
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
        });
    });
    draw(&mut f);
    f.update(|picker, cx| picker.move_cursor(49, cx));
    draw(&mut f);
    f.update(|picker, cx| {
        picker
            .browse
            .listing
            .update(cx, |view, _| view.set_scroll(0.));
    });
    draw(&mut f);
    let picker = f.picker.clone();
    let (frame, quads, scale) = f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| picker.user_set_view("list", cx));
        window.refresh();
        window.draw(cx).clear(cx);
        (
            drawn_frame(picker.read(cx), cx),
            window.painted_quads(),
            window.scale_factor(),
        )
    });
    assert_eq!(cursor_indices(&frame), [49], "final row on Frame 1");
    let (_, _, drawn_scroll, row, body) = list_frame(&mut f);
    let max = (50. * row - body).max(0.);
    assert!((drawn_scroll - max).abs() < 0.01);
    assert!(
        (body % row).min(12.).floor() > 0.,
        "baseline scroll=0 would paint fade: row={row} body={body}"
    );
    let fade = quads.iter().find(|quad| {
        format!("{:?}", quad.background).contains("LinearGradient")
            && quad.bounds.size.height.0 <= 13. * scale
    });
    assert!(
        fade.is_none(),
        "Frame 1 paints no bottom fade at EOF: {fade:?}"
    );
}

#[gpui::test]
fn r18_hovered_scrollbar_and_list_fade_match_first_switched_frame(cx: &mut TestAppContext) {
    hover_repeat(cx);
    list_fade(cx);
}
