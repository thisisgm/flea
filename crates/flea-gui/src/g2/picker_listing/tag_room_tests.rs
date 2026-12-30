//! The chooser's first tag keeps the rows on screen, and a cursor it brings in is still revealed whole.
use super::super::{
    view::ListingView,
    view_tests::{english, listed},
};
use crate::{
    grid::{geometry::Density, layout::Layout, Shown},
    list::Typeface,
};
use gpui::{px, size, Entity, TestAppContext, VisualTestContext};

const TOTAL: usize = 12_000;
const DENSITIES: [(Density, bool); 4] = [
    (Density::Tight, true),
    (Density::Compact, true),
    (Density::Normal, false),
    (Density::Comfortable, false),
];

fn receive(view: &mut ListingView, tagged: bool) {
    let rows: Vec<_> = (0..1800)
        .map(|at| {
            let tag = if tagged && at == 0 {
                r#","tg":["Red"]"#
            } else {
                ""
            };
            format!(r#"{{"n":"file-{at}.txt","d":false,"s":0,"m":0,"p":420,"i":""{tag}}}"#)
        })
        .collect();
    let (listing, rows) = (view.generation(), rows.join(","));
    let line = format!(r#"{{"t":"rows","start":0,"listing":{listing},"rows":[{rows}]}}"#);
    assert!(view.receive(listing, &line));
}

fn open(view: &mut ListingView, path: &str) {
    view.open(path);
    assert!(view.receive(view.generation(), &listed(TOTAL)));
}

fn draw(view: &Entity<ListingView>, cx: &mut VisualTestContext) -> (Layout, f32) {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked_with_frame();
    view.update(cx, |view, _| {
        let state = view.grid_state();
        let state = state.borrow();
        assert_eq!(state.scroll, view.scroll_y(), "the frame paints the scroll");
        (state.layout.unwrap(), state.scroll)
    })
}

fn chooser(cx: &mut TestAppContext, density: Density) -> (Entity<ListingView>, VisualTestContext) {
    let (view, mut cx) =
        cx.add_window_view(|_, _| ListingView::new(english(), Typeface::omarchy_default()));
    cx.simulate_resize(size(px(908.), px(560.)));
    view.update(&mut cx, |view, _| {
        view.surface.grid.density = density;
        view.set_view("grid");
        open(view, "/big");
        receive(view, false);
    });
    draw(&view, &mut cx);
    (view, cx)
}

#[gpui::test]
fn a_first_tag_never_moves_the_choosers_rows(cx: &mut TestAppContext) {
    for (density, grows) in DENSITIES {
        let (view, mut cx) = chooser(cx, density);
        for (round, at) in ["top", "bottom", "outside"].into_iter().enumerate() {
            view.update(&mut cx, |view, _| {
                open(view, &format!("/round-{round}"));
                receive(view, false);
            });
            let before = draw(&view, &mut cx).0;
            let scroll = before.row_top(100) + 100.;
            let drawn = before.drawn(scroll);
            let cursor = [drawn.start, drawn.end - 1, 0][round];
            let cell = before.cell(scroll, cursor);
            assert!(
                cell.y < 0. || cell.bottom() > before.height,
                "{density:?} {at}"
            );
            view.update(&mut cx, |view, _| {
                view.listing_mut().move_cursor(cursor);
                view.set_scroll_y(scroll);
            });
            assert_eq!(draw(&view, &mut cx).1, scroll);
            view.update(&mut cx, |view, _| receive(view, true));
            let (after, scroll) = draw(&view, &mut cx);
            assert_eq!(after.cell_height > before.cell_height, grows, "{density:?}");
            assert_eq!(scroll, after.row_top(100) + 100., "{density:?} {at}");
        }
    }
}

#[gpui::test]
fn a_cursor_move_with_the_first_tagged_rows_shows_the_whole_tile(cx: &mut TestAppContext) {
    for (density, _) in DENSITIES {
        let (view, mut cx) = chooser(cx, density);
        view.update(&mut cx, |view, _| {
            open(view, "/tagged");
            receive(view, true);
            view.listing_mut().move_cursor(600);
            view.reveal();
        });
        let (layout, scroll) = draw(&view, &mut cx);
        let cell = layout.cell(scroll, 600);
        assert!(
            cell.y >= 0. && cell.bottom() <= layout.height,
            "{density:?}: {cell:?}"
        );
        assert_eq!(layout.total, Shown::All(TOTAL).total());
    }
}
