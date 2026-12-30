//! Delayed remap controls for the mounted contents search.
use super::*;
use gpui::{px, size};

pub(super) fn crossing_shrink(cx: &mut TestAppContext, remaining: usize) {
    let (handle, _, count, mut read) = scrolled_at(cx, 600);
    frame(cx, handle);
    let crossing = edit(cx, handle, |shell, _, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        pane.requests.cancel();
        pane.scroll_to(if remaining == 100 { 950. } else { 250. } * pane.row_height());
        let (start, count) = pane.wanted_window().expect("an old scroll is in flight");
        pane.scroll_to(600. * pane.row_height());
        pane.cursor = 605;
        assert_eq!(pane.held.row(605).unwrap().name, "result-0605.txt");
        let start = start.min(remaining);
        (start, count.min(remaining - start))
    });
    if remaining == 100 {
        assert_eq!(crossing, (100, 0), "the backend clamps the empty tail");
    } else {
        assert!(crossing.0 > 0);
        assert_eq!(
            crossing.1, count,
            "the crossing slice has the replacement length"
        );
    }
    crossing_refresh(cx, handle, &mut read, (remaining, count), crossing);
}

pub(super) fn crossing_first_scroll(cx: &mut TestAppContext) {
    let (handle, mut read) = contents_needle(cx);
    snapshot_n(cx, handle, 6, 16, &paths("initial.txt", 1000), true);
    let (first, crossing) = edit(cx, handle, |shell, _, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        pane.requests.cancel();
        pane.requests.initial_first = None;
        let first = pane.held.rows.len();
        pane.cursor = first - 3;
        pane.scroll_to((first - 5) as f32 * pane.row_height());
        let crossing = pane
            .wanted_window()
            .expect("first scroll requests more rows");
        (first, crossing)
    });
    assert!(crossing.1 > first);
    crossing_refresh(cx, handle, &mut read, (999, first), crossing);
}

fn crossing_refresh(
    cx: &mut TestAppContext,
    handle: Handle,
    read: &mut impl FnMut() -> Option<String>,
    (total, count): (usize, usize),
    (crossing_start, crossing_count): (usize, usize),
) {
    let (cursor, scroll) = edit(cx, handle, |shell, _, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        (pane.cursor, pane.scroll_y)
    });
    window_reply(
        cx,
        handle,
        (17, 0, total.min(count)),
        (42, 200),
        Some((total, count)),
    );
    check_remap(read, 16, cursor);
    window_reply(
        cx,
        handle,
        (17, crossing_start, crossing_count),
        (7, 100),
        None,
    );
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            (host.pane.held.listing, host.pane.cursor, host.pane.scroll_y),
            (16, cursor, scroll)
        );
        assert_eq!(shell.contents_blocks(0).unwrap().listing, 16);
    });
    reply(
        cx,
        handle,
        0,
        r#"{"t":"searchremap","ok":true,"gen":6,"from":16,"listing":17,"rows":[],"cursor":null}"#,
    );
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let pane = &host.pane;
        assert!(
            host.error.is_none(),
            "crossing reply caused {:?}",
            host.error
        );
        assert!(pane.swap.pending.is_none());
        assert!(host.search.kept.is_none());
        let held = &pane.held;
        let expected = (17, total, 0, total.min(count));
        assert_eq!(
            (held.listing, held.total, held.start, held.rows.len()),
            expected
        );
        let bottom = (total as f32 * pane.row_height() - pane.viewport_height()).max(0.);
        assert_eq!(
            (pane.cursor, pane.scroll_y),
            (cursor.min(total - 1), scroll.min(bottom))
        );
        let blocks = shell
            .contents_blocks(0)
            .expect("replacement match lines survive the crossing reply");
        assert_eq!(
            (
                blocks.listing,
                blocks.total,
                blocks.start,
                blocks.blocks.len()
            ),
            expected
        );
        for (index, block) in blocks.blocks.iter().enumerate() {
            assert_eq!(block.row.name, format!("result-{index:04}.txt"));
            assert_eq!(
                (block.row.size, block.row.mtime, block.line.as_str()),
                (42, 200, "needle")
            );
        }
    });
}

pub(super) fn selection(shift: isize) {
    let mut cx = crate::list::bench::real_cx();
    let cursor = 435;
    let offscreen = 900;
    let (handle, start, count, mut read) = scrolled_at(&mut cx, cursor);
    cx.platform()
        .window(handle.into())
        .unwrap()
        .simulate_resize(size(px(1280.), px(800.)));
    edit(&mut cx, handle, |shell, _, _| {
        shell.view = crate::window::startup::View::List
    });
    results(&mut cx, handle);
    edit(&mut cx, handle, |shell, window, cx| {
        window.activate_window();
        window.focus(&shell.focus, cx);
    });
    cx.run_until_parked();
    frame(&mut cx, handle);
    edit(&mut cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_mut().unwrap();
        let pane = &mut host.pane;
        pane.cursor = cursor;
        pane.scroll_to((cursor + 1) as f32 * pane.row_height() - pane.viewport_height());
        *host.selected = vec![cursor, offscreen];
        host.input.selection.changed(&host.selected);
        assert!(pane.held.row(offscreen).is_none());
    });
    let before = selection_draw(&mut cx, handle);
    before.check(16, 1000, 7, [cursor, offscreen]);
    let total = 1000usize.checked_add_signed(shift).unwrap();
    shifted_window_reply(
        &mut cx,
        handle,
        (17, start, count),
        (42, 200),
        Some((total, count)),
        shift,
    );
    check_remap(&mut read, 16, cursor);
    reply(
        &mut cx,
        handle,
        0,
        &format!(
            r#"{{"t":"searched","n":{total},"scanned":4,"ms":1,"cancelled":false,"gen":6,"walking":false}}"#
        ),
    );
    let pending = selection_draw(&mut cx, handle);
    assert_eq!(
        pending, before,
        "the pre-remap frame must retain every visible field"
    );
    let cursor = cursor.checked_add_signed(shift).unwrap();
    let offscreen = offscreen.checked_add_signed(shift).unwrap();
    reply(
        &mut cx,
        handle,
        0,
        &format!(
            r#"{{"t":"searchremap","ok":true,"gen":6,"from":16,"listing":17,"rows":[{cursor},{offscreen}],"cursor":{cursor}}}"#
        ),
    );
    let after = selection_draw(&mut cx, handle);
    after.check(17, total, 42, [cursor, offscreen]);
    assert_eq!(after.screen_y, before.screen_y);
}

#[derive(Debug, PartialEq)]
struct SelectionDraw {
    listing: usize,
    cursor: usize,
    path: String,
    size: u64,
    screen_y: f32,
    selected: Vec<usize>,
    filled: bool,
    footer: String,
    total: usize,
    found: String,
}

impl SelectionDraw {
    fn check(&self, listing: usize, total: usize, size: u64, selected: [usize; 2]) {
        assert_eq!(self.listing, listing);
        assert_eq!(self.cursor, selected[0]);
        assert_eq!(self.path, "result-0435.txt");
        assert_eq!(self.size, size);
        assert_eq!(self.selected, selected);
        assert!(
            self.filled,
            "the focused block has a painted selection fill"
        );
        assert_eq!(self.total, total);
        assert!(
            self.footer
                .replace(',', "")
                .starts_with(&format!("2 of {total} selected")),
            "{}",
            self.footer
        );
        assert!(
            self.found.replace(',', "") == format!("{total} found"),
            "{}",
            self.found
        );
    }
}

fn selection_draw(cx: &mut TestAppContext, handle: Handle) -> SelectionDraw {
    frame(cx, handle);
    edit(cx, handle, |shell, window, cx| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.error.is_none(), "{:?}", host.error);
        let pane = &host.pane;
        let shown = shell
            .contents_blocks(0)
            .expect("the drawn contents have match lines");
        let row = &shown
            .block(pane.cursor)
            .expect("the focused hit is loaded")
            .row;
        let footer = shell.surfaces[0].footer.as_ref().unwrap().read(cx);
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let palette = crate::list::Palette::inherited(&window.text_style(), theme);
        let scale = window.scale_factor();
        let list = host.list.borrow();
        let drawn = &list.drawn;
        let pitch = pane.row_height();
        let screen_y = f32::from(drawn.bounds.top()) + pane.cursor as f32 * pitch - drawn.scroll_y;
        let (outlined_fill, _) = crate::palette::Selection::stroke(
            palette.background,
            palette.marked,
            palette.accent_frame,
        );
        let filled = window.painted_quads().iter().any(|quad| {
            let fill = quad.background.as_solid();
            (quad.bounds.top().as_f32() - screen_y * scale).abs() < 1.
                && quad.bounds.size.width.as_f32() > 100. * scale
                && quad.bounds.size.height.as_f32() == pitch * scale
                && (fill == Some(palette.marked) || fill == Some(outlined_fill))
        });
        SelectionDraw {
            listing: shown.listing,
            cursor: pane.cursor,
            path: row.name.clone(),
            size: row.size,
            screen_y,
            selected: host.selected.clone(),
            filled,
            footer: footer.counts_text.text(),
            total: footer.total,
            found: host
                .search
                .owner
                .words(&shell.locale.catalog, &host.path, "", false)
                .note,
        }
    })
}
