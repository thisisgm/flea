use super::*;
use flea::json::{escape, field_usize};

#[path = "search_contents_remap_draws.rs"]
mod remap_draws;

fn window_reply(
    cx: &mut TestAppContext,
    handle: Handle,
    (listing, start, count): (u64, usize, usize),
    (size, mtime): (usize, usize),
    listed: Option<(usize, usize)>,
) {
    shifted_window_reply(
        cx,
        handle,
        (listing, start, count),
        (size, mtime),
        listed,
        0,
    );
}

fn shifted_window_reply(
    cx: &mut TestAppContext,
    handle: Handle,
    (listing, start, count): (u64, usize, usize),
    (size, mtime): (usize, usize),
    listed: Option<(usize, usize)>,
    shift: isize,
) {
    let matches: Vec<_> = (start..start + count)
        .map(|row| {
            let name_index = row.checked_add_signed(-shift).unwrap();
            let path = format!("result-{name_index:04}.txt");
            ContentsMatch {
                row,
                path_bytes: path.as_bytes().to_vec(),
                path,
                line_no: 1,
                line: "needle".into(),
                operable: true,
            }
        })
        .collect();
    let rows = matches
        .iter()
        .map(|hit| {
            let name = escape(&hit.path);
            format!(
                r#"{{"n":"{name}","d":false,"s":{size},"m":{mtime},"p":33188,"i":"text-plain"}}"#
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let metadata = ContentsMatches {
        r#gen: 6,
        listing,
        start,
        matches,
    };
    reply(cx, handle, 0, &metadata.line());
    if let Some((total, asked)) = listed {
        reply(
            cx,
            handle,
            0,
            &format!(
                r#"{{"t":"listed","path":"/files","n":{total},"gen":6,"listing":{listing},"windowCount":{asked}}}"#
            ),
        );
    }
    reply(
        cx,
        handle,
        0,
        &format!(r#"{{"t":"rows","start":{start},"gen":6,"listing":{listing},"rows":[{rows}]}}"#),
    );
}

fn scrolled(cx: &mut TestAppContext) -> (Handle, usize, usize) {
    let (handle, start, count, _) = scrolled_at(cx, 600);
    (handle, start, count)
}

fn scrolled_at(
    cx: &mut TestAppContext,
    first_row: usize,
) -> (Handle, usize, usize, impl FnMut() -> Option<String> + use<>) {
    let (handle, mut read) = contents_needle(cx);
    let first = std::iter::from_fn(&mut read)
        .filter(|line| field_usize(line, "gen") == Some(6))
        .last()
        .and_then(|line| field_usize(&line, "count"))
        .expect("the query sent its first count");
    snapshot_n(cx, handle, 6, 16, &paths("initial.txt", 1000), true);
    let request = edit(cx, handle, |shell, _, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        pane.requests.cancel();
        let visible = pane.visible_rows();
        pane.requests
            .wanted(&pane.held, first_row, visible)
            .expect("a scroll beyond the first rows requests a new window")
    });
    assert!(request.start > 100 && request.count > first);
    window_reply(
        cx,
        handle,
        (16, request.start, request.count),
        (7, 100),
        None,
    );
    edit(cx, handle, |shell, _, _| {
        let held = &shell.panes[0].as_ref().unwrap().pane.held;
        assert_eq!(
            (held.start, held.rows.len()),
            (request.start, request.count)
        );
        assert_eq!((held.rows[0].size, held.rows[0].mtime), (7, 100));
    });
    (handle, request.start, request.count, read)
}

fn check_remap(read: &mut impl FnMut() -> Option<String>, from: usize, cursor: usize) {
    let request = std::iter::from_fn(read)
        .find(|line| flea::json::field_str(line, "c").as_deref() == Some("searchremap"))
        .expect("the refresh requests a remap");
    assert_eq!(field_usize(&request, "from"), Some(from));
    assert_eq!(field_usize(&request, "cursor"), Some(cursor));
}

#[gpui::test]
fn contents_refresh_lands_scrolled_metadata(cx: &mut TestAppContext) {
    let (handle, start, count) = scrolled(cx);
    let scroll = edit(cx, handle, |shell, _, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        pane.scroll_to(600. * pane.row_height());
        pane.cursor = 605;
        pane.scroll_y
    });
    window_reply(
        cx,
        handle,
        (17, start, count),
        (42, 200),
        Some((1000, count)),
    );
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.error.is_none(), "{:?}", host.error);
        assert!(host.pane.swap.pending.is_none());
        assert_eq!(host.pane.scroll_y, scroll, "row 600 stays at the top");
        assert_eq!(host.pane.cursor, 605);
        let held = &host.pane.held;
        assert_eq!(
            (held.listing, held.start, held.rows.len()),
            (17, start, count)
        );
        assert_eq!((held.rows[0].size, held.rows[0].mtime), (42, 200));
        assert_eq!(shell.contents_blocks(0).unwrap().listing, 17);
    });
}

#[gpui::test]
fn contents_refresh_lands_after_shrinking_past_the_scrolled_start(cx: &mut TestAppContext) {
    let (handle, _, count, mut read) = scrolled_at(cx, 600);
    frame(cx, handle);
    let scroll = edit(cx, handle, |shell, _, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        pane.scroll_to(600. * pane.row_height());
        pane.cursor = 605;
        pane.scroll_y
    });
    let remaining = 100;
    window_reply(
        cx,
        handle,
        (17, 0, remaining),
        (7, 100),
        Some((remaining, count)),
    );
    check_remap(&mut read, 16, 605);
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!(pane.held.listing, 16);
        assert_eq!(pane.held.row(pane.cursor).unwrap().name, "result-0605.txt");
        assert_eq!(pane.scroll_y, scroll);
        assert_eq!(shell.contents_blocks(0).unwrap().listing, 16);
    });
    reply(
        cx,
        handle,
        0,
        r#"{"t":"searchremap","ok":true,"gen":6,"from":16,"listing":17,"rows":[],"cursor":null}"#,
    );
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.error.is_none(), "{:?}", host.error);
        assert!(host.pane.swap.pending.is_none());
        let held = &host.pane.held;
        assert_eq!(
            (held.listing, held.total, held.start, held.rows.len()),
            (17, remaining, 0, remaining)
        );
        assert_eq!(host.pane.cursor, remaining - 1);
        let bottom =
            (remaining as f32 * host.pane.row_height() - host.pane.viewport_height()).max(0.);
        assert_eq!(host.pane.scroll_y, bottom);
        assert_eq!(shell.contents_blocks(0).unwrap().total, remaining);
    });

    window_reply(cx, handle, (18, 0, 0), (0, 0), Some((0, count)));
    check_remap(&mut read, 17, remaining - 1);
    reply(
        cx,
        handle,
        0,
        r#"{"t":"searchremap","ok":true,"gen":6,"from":17,"listing":18,"rows":[],"cursor":null}"#,
    );
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.error.is_none(), "{:?}", host.error);
        assert!(host.pane.swap.pending.is_none());
        assert_eq!((host.pane.held.listing, host.pane.held.total), (18, 0));
    });
}

#[gpui::test]
fn contents_refresh_releases_crossing_scroll_request(cx: &mut TestAppContext) {
    let (handle, start, count) = scrolled(cx);
    let (old_start, old_count) = edit(cx, handle, |shell, _, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        pane.requests.cancel();
        pane.scroll_to(100. * pane.row_height());
        let asked = pane.wanted_window().expect("row 100 needs a new window");
        pane.scroll_to(600. * pane.row_height());
        asked
    });
    window_reply(
        cx,
        handle,
        (17, start, count),
        (42, 200),
        Some((1000, count)),
    );
    window_reply(cx, handle, (17, old_start, old_count), (42, 200), None);
    let (next_start, next_count) = edit(cx, handle, |shell, _, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        assert_eq!(pane.held.listing, 17);
        assert!(pane.held.row(100).is_none());
        pane.scroll_to(100. * pane.row_height());
        pane.wanted_window()
            .expect("the new listing can request row 100")
    });
    window_reply(cx, handle, (17, next_start, next_count), (42, 200), None);
    edit(cx, handle, |shell, _, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!(pane.held.row(100).unwrap().size, 42);
        assert!(pane.requests.outstanding.is_none());
    });
}

#[gpui::test]
fn contents_refresh_anchors_visible_cursor_when_hits_insert_above(cx: &mut TestAppContext) {
    refresh_shifted_viewport(cx, 2, true);
}

#[gpui::test]
fn contents_refresh_anchors_visible_cursor_when_hits_leave_above(cx: &mut TestAppContext) {
    refresh_shifted_viewport(cx, -2, true);
}

#[gpui::test]
fn contents_refresh_keeps_scroll_when_cursor_is_offscreen(cx: &mut TestAppContext) {
    refresh_shifted_viewport(cx, 2, false);
}

fn refresh_shifted_viewport(cx: &mut TestAppContext, shift: isize, visible: bool) {
    let cursor = 435;
    let (handle, start, count, mut read) = scrolled_at(cx, cursor);
    frame(cx, handle);
    let (scroll, offset) = edit(cx, handle, |shell, _, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        pane.cursor = cursor;
        let bottom = (cursor + 1) as f32 * pane.row_height();
        pane.scroll_to(if visible {
            bottom - pane.viewport_height()
        } else {
            bottom + pane.row_height()
        });
        assert_eq!(pane.held.row(cursor).unwrap().name, "result-0435.txt");
        (
            pane.scroll_y,
            cursor as f32 * pane.row_height() - pane.scroll_y,
        )
    });

    let total = 1000usize.checked_add_signed(shift).unwrap();
    shifted_window_reply(
        cx,
        handle,
        (17, start, count),
        (7, 100),
        Some((total, count)),
        shift,
    );
    check_remap(&mut read, 16, cursor);
    let remapped = cursor.checked_add_signed(shift).unwrap();
    let check_frame = |cx: &mut TestAppContext| {
        frame(cx, handle);
        edit(cx, handle, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.error.is_none(), "{:?}", host.error);
            let pane = &host.pane;
            assert_eq!(pane.held.listing, 17);
            assert_eq!(pane.cursor, remapped);
            assert_eq!(pane.held.row(remapped).unwrap().name, "result-0435.txt");
            if visible {
                assert_eq!(
                    remapped as f32 * pane.row_height() - pane.scroll_y,
                    offset,
                    "visible focus must keep its screen Y on every draw"
                );
            } else {
                assert_eq!(
                    pane.scroll_y, scroll,
                    "offscreen focus must leave scroll alone"
                );
            }
            let first = (pane.scroll_y / pane.row_height()).floor() as usize;
            let end =
                ((pane.scroll_y + pane.viewport_height()) / pane.row_height()).ceil() as usize;
            assert!((first..end).all(|index| pane.held.row(index).is_some()));
            assert_eq!(shell.contents_blocks(0).unwrap().listing, 17);
        });
    };
    check_frame(cx);
    reply(
        cx,
        handle,
        0,
        &format!(
            r#"{{"t":"searchremap","ok":true,"gen":6,"from":16,"listing":17,"rows":[],"cursor":{remapped}}}"#
        ),
    );

    check_frame(cx);
}

#[gpui::test]
fn contents_refresh_crossing_empty_tail_keeps_the_replacement(cx: &mut TestAppContext) {
    remap_draws::crossing_shrink(cx, 100);
}

#[gpui::test]
fn contents_refresh_crossing_nonempty_window_keeps_the_replacement(cx: &mut TestAppContext) {
    remap_draws::crossing_shrink(cx, 599);
}

#[gpui::test]
fn contents_refresh_crossing_first_scroll_keeps_the_replacement(cx: &mut TestAppContext) {
    remap_draws::crossing_first_scroll(cx);
}

#[test]
fn contents_refresh_keeps_selection_and_count_with_no_shift() {
    remap_draws::selection(0);
}

#[test]
fn contents_refresh_keeps_selection_and_count_with_two_insertions() {
    remap_draws::selection(2);
}

#[test]
fn contents_refresh_keeps_selection_and_count_with_two_removals() {
    remap_draws::selection(-2);
}
