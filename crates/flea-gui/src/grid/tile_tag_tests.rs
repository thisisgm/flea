//! Tag dots stay on their own tile: inside its plate and the viewport, and off a drop target's verb.
use super::First;
use crate::grid::{
    captions::tests::KHMER,
    element::{Decor, DropKind, GridElement, GridState, Overlay, Plain},
    geometry::{cell_height_for, grid_pad_y, Density, Metrics, ThumbSize},
    layout::Layout,
    GridView,
};
use flea::{
    protocol::RowFacts,
    ui_logic_rail_places::tags::{
        tile_mark_reserve, tile_mark_top, DOT_GAP, DOT_SIZE, SWATCH_SIZE, TILE_MARK_FOOT,
        TILE_TALL_LEAD,
    },
};
use gpui::{prelude::*, px, Context, Render, Window};
use std::{cell::RefCell, rc::Rc};

const WIDTH: f32 = 908.;
const DENSITIES: [Density; 4] = [
    Density::Tight,
    Density::Compact,
    Density::Normal,
    Density::Comfortable,
];

struct Marked;
impl crate::grid::FocusFacts for Marked {
    fn cursor(&self) -> usize {
        0
    }
    fn selected(&self, _: usize) -> bool {
        true
    }
}

struct Host {
    held: Rc<crate::pane::Held>,
    state: Rc<RefCell<GridState>>,
    density: Density,
    height: f32,
    selected: bool,
    reserved: f32,
    drop: Option<(usize, DropKind)>,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut view = GridView::new(Metrics::board(), (WIDTH, self.height));
        view.density = self.density;
        view.tag_mark = self.reserved;
        let focus: Rc<dyn crate::grid::FocusFacts> = if self.selected {
            Rc::new(Marked)
        } else {
            Rc::new(First)
        };
        gpui::div()
            .w(px(WIDTH))
            .h(px(self.height))
            .child(GridElement::new(
                Rc::clone(&self.held),
                None,
                view,
                focus,
                Rc::new(Plain) as Rc<dyn Decor>,
                Overlay {
                    drop: self.drop,
                    ..Overlay::default()
                },
                Rc::clone(&self.state),
            ))
    }
}

/// One painted quad in grid pixels: left, top, right and bottom as the device snapped them, and its radius.
type Quad = ([f32; 4], f32);

/// Six tiles a row: a Khmer and a Latin name of two lines, both tagged, then plain ones, over a second row alike.
fn painted(
    cx: &mut gpui::TestAppContext,
    host: impl FnOnce(&mut Host),
) -> (Rc<RefCell<GridState>>, Vec<Quad>) {
    let row = |at: usize| RowFacts {
        name: match at % 6 {
            0 => KHMER[2].repeat(2),
            1 => "my-typography-in-lisbon-1.jpeg".into(),
            _ => format!("plain-{at}.txt"),
        },
        tags: (at % 6 < 2).then(|| vec!["Red".into(), "Blue".into()]),
        ..Default::default()
    };
    let state = Rc::new(RefCell::new(GridState::new(gpui::font("JetBrains Mono"))));
    let mut made = Host {
        held: crate::list::bench::held((0..12).map(row).collect()),
        state: Rc::clone(&state),
        density: Density::Compact,
        height: 600.,
        selected: true,
        reserved: DOT_SIZE,
        drop: None,
    };
    host(&mut made);
    let handle = cx.add_window(|_, _| made);
    let quads = cx
        .update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            let origin = state.borrow().bounds.origin;
            let (left, top) = (f32::from(origin.x), f32::from(origin.y));
            let edge = |quad: &gpui::Quad| {
                let (x, y) = (
                    quad.bounds.origin.x.0 / scale - left,
                    quad.bounds.origin.y.0 / scale - top,
                );
                let (width, height) = (
                    quad.bounds.size.width.0 / scale,
                    quad.bounds.size.height.0 / scale,
                );
                (
                    [x, y, x + width, y + height],
                    quad.corner_radii.top_left.0 / scale,
                )
            };
            window.painted_quads().iter().map(edge).collect()
        })
        .unwrap();
    (state, quads)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn dots(quads: &[Quad]) -> Vec<Quad> {
    let size = |[left, top, right, bottom]: [f32; 4]| (right - left, bottom - top);
    quads
        .iter()
        .filter(|quad| {
            let (width, height) = size(quad.0);
            near(width, DOT_SIZE) && near(height, DOT_SIZE)
        })
        .copied()
        .collect()
}

fn flush_height(density: Density) -> f32 {
    let board = Metrics::board();
    let mut view = GridView::new(board, (WIDTH, 600.));
    (view.density, view.tag_mark) = (density, DOT_SIZE);
    view.layout(crate::grid::Shown::All(12)).row_top(1)
}

#[gpui::test]
fn selected_dots_end_inside_their_painted_plate_and_the_viewport(cx: &mut gpui::TestAppContext) {
    for density in DENSITIES {
        // A viewport that ends on the first tile row's own foot, then one with the next row under it.
        for (height, rows) in [(flush_height(density), 1), (600., 2)] {
            let (state, quads) =
                painted(cx, |host| (host.density, host.height) = (density, height));
            let state = state.borrow();
            let layout = state.layout.unwrap();
            let dots = dots(&quads);
            assert_eq!(dots.len(), rows * 4, "{density:?}: two dots a tagged tile");
            let tagged = (0..rows).flat_map(|row| [row * 6, row * 6 + 1]);
            for (at, pair) in tagged.zip(dots.chunks(2)) {
                let tile = state.drawn_row(at).unwrap();
                let frame = layout.frame(tile.cell);
                assert!(tile.selected && tile.lines == 2);
                assert!(
                    quads
                        .iter()
                        .any(|(edge, _)| near(edge[1], frame.y) && near(edge[3], frame.bottom())),
                    "{density:?}: row {at} paints its selection plate"
                );
                assert!(near(pair[1].0[0] - pair[0].0[0], DOT_SIZE + DOT_GAP));
                for ([left, top, right, bottom], radius) in pair {
                    assert!(near(*radius, DOT_SIZE / 2.), "a full circle");
                    // A quad snaps to the nearest device pixel, so its top may sit half a pixel off the plan.
                    assert!(*top >= tile.caption.bottom(), "{density:?} {at}: {top}");
                    assert!(*bottom <= frame.bottom() - 1., "{density:?} {at}: {bottom}");
                    assert!(*bottom <= height - 1., "{density:?} {at}: {bottom}");
                    assert!(*left >= tile.caption.x && *right <= tile.caption.right());
                    if let Some(next) = state.drawn_row(at + 6).filter(|_| rows == 2) {
                        assert!(*bottom < next.cell.y, "{density:?}: over row {}", at + 6);
                    }
                }
            }
        }
    }
}

#[gpui::test]
fn a_tile_with_no_room_reserved_still_keeps_its_dots_off_the_next_row(
    cx: &mut gpui::TestAppContext,
) {
    for density in DENSITIES {
        let (state, quads) = painted(cx, |host| (host.density, host.reserved) = (density, 0.));
        let state = state.borrow();
        let dots = dots(&quads);
        assert_eq!(dots.len(), 8, "{density:?}");
        for (at, pair) in [0, 1, 6, 7].into_iter().zip(dots.chunks(2)) {
            let plate = state
                .layout
                .unwrap()
                .frame(state.drawn_row(at).unwrap().cell);
            for ([_, _, _, bottom], _) in pair {
                assert!(*bottom <= plate.bottom() - 1., "{density:?} {at}: {bottom}");
            }
        }
    }
}

#[test]
fn every_plate_holds_a_tall_caption_over_a_dot_and_over_a_framed_digit() {
    let large = Metrics {
        gap: 13.,
        pad_x: 20.,
        min_cell: 208.,
        caption_line: 17. * 15. / 11.,
        ..Metrics::board()
    };
    for metrics in [Metrics::board(), large] {
        // The tallest line box a script adds past the board's own two lines.
        let tall = (TILE_TALL_LEAD * metrics.caption_line).ceil() as usize;
        assert!(tall >= 5);
        for (density, mark) in DENSITIES
            .iter()
            .flat_map(|density| [(*density, DOT_SIZE), (*density, SWATCH_SIZE)])
        {
            let layout = |mark| {
                Layout::new(
                    metrics,
                    (WIDTH, 600.),
                    ThumbSize::MEDIUM,
                    density,
                    12,
                    (0., mark),
                )
            };
            let grid = layout(mark);
            let cell = grid.cell(0., 0);
            let frame = grid.frame(cell);
            for excess in 0..=tall {
                let caption = grid.caption(cell, false, 2);
                let foot = caption.y + caption.height.ceil() + excess as f32;
                let top = foot + tile_mark_top(frame.bottom() - foot, mark);
                assert!(top >= foot, "{density:?} {mark} +{excess}: on the caption");
                assert!(top + mark <= frame.bottom() - TILE_MARK_FOOT);
                assert!(top + mark < grid.cell(0., grid.columns).y);
            }
            // An untagged folder keeps the board's own cell.
            let pad = grid_pad_y(metrics.pad_x, density);
            let board = cell_height_for(64., metrics.gap, metrics.caption_height().ceil(), pad);
            let reserve = tile_mark_reserve(pad - metrics.hairline, metrics.caption_line, mark);
            assert_eq!(layout(0.).cell_height, board);
            assert_eq!(grid.cell_height, board + reserve);
        }
    }
    let heights = |mark| {
        DENSITIES.map(|density| {
            let mut view = GridView::new(Metrics::board(), (WIDTH, 600.));
            (view.density, view.tag_mark) = (density, mark);
            view.layout(crate::grid::Shown::All(12)).cell_height
        })
    };
    assert_eq!(heights(0.), [120., 134., 148., 162.]);
    assert_eq!(heights(DOT_SIZE), [131., 138., 148., 162.]);
}

#[gpui::test]
fn a_drop_target_draws_its_verb_and_no_dots_until_the_cue_clears(cx: &mut gpui::TestAppContext) {
    for (density, selected) in DENSITIES.iter().flat_map(|at| [(*at, false), (*at, true)]) {
        let mut in_target = |drop: Option<DropKind>| {
            let (state, quads) = painted(cx, |host| {
                (host.density, host.selected) = (density, selected);
                host.drop = drop.map(|kind| (1, kind));
            });
            let state = state.borrow();
            let cell = state.drawn_row(1).unwrap().cell;
            let dots = dots(&quads);
            let inside = dots
                .iter()
                .filter(|(edge, _)| cell.contains(edge[0], edge[1]))
                .count();
            (inside, dots.len() - inside)
        };
        assert_eq!(in_target(None), (2, 6), "{density:?}");
        for kind in [DropKind::Move, DropKind::Copy, DropKind::Link] {
            assert_eq!(in_target(Some(kind)), (0, 6), "{density:?} {kind:?}");
        }
        assert_eq!(in_target(None), (2, 6), "{density:?}");
    }
}
