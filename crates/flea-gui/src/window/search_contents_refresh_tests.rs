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
