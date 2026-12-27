use super::*;
use flea::json::{escape, field_usize};

fn window_reply(
    cx: &mut TestAppContext,
    handle: Handle,
    (listing, start, count): (u64, usize, usize),
    (size, mtime): (usize, usize),
    listed: Option<(usize, usize)>,
) {
    let matches: Vec<_> = (start..start + count)
        .map(|row| {
            let path = format!("file-{row:04}.txt");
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
            .wanted(&pane.held, 600, visible)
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
    (handle, request.start, request.count)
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
    let (handle, _, count) = scrolled(cx);
    edit(cx, handle, |shell, _, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        pane.scroll_to(600. * pane.row_height());
        pane.cursor = 605;
    });
    let remaining = 100;
    window_reply(
        cx,
        handle,
        (17, 0, remaining),
        (7, 100),
        Some((remaining, count)),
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
