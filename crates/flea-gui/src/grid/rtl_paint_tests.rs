//! RTL painted match-highlight bounds for List and Grid plus RTL two-line Grid centering.
use crate::{
    grid::{
        element::{GridElement, GridState, Overlay, Plain},
        geometry::Metrics,
        FocusFacts, GridView,
    },
    list::{element::ListElement, pane::Held, ListState, RowStates, Typeface},
};
use flea::protocol::RowFacts;
use gpui::{div, prelude::*, px, size, Context, Render, TestAppContext, Window};
use std::{cell::RefCell, rc::Rc};

fn regular_row(name: &str) -> RowFacts {
    RowFacts {
        name: name.into(),
        mode: 0o100644,
        ..RowFacts::default()
    }
}

struct ListRtlWashHarness {
    held: Rc<Held>,
    state: Rc<RefCell<ListState>>,
}

impl Render for ListRtlWashHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let states = RowStates::cursor_only(1, 1);
        div().size_full().child(ListElement::with_states(
            self.held.clone(),
            0.,
            states,
            self.state.clone(),
        ))
    }
}

#[gpui::test]
fn rtl_list_match_highlight_lands_on_matched_glyphs(cx: &mut TestAppContext) {
    let face = Typeface::omarchy_default();
    let state = Rc::new(RefCell::new(ListState::new(face)));
    state.borrow_mut().view.query = "re".into();
    let held = Rc::new(Held {
        listing: 1,
        total: 2,
        start: 0,
        rows: vec![regular_row("Projects"), regular_row("Other")],
    });
    let (_view, mut cx) = cx.add_window_view(|window, _| {
        window.set_scale_factor(1.);
        window.set_layout_mirrored(true);
        ListRtlWashHarness {
            held,
            state: state.clone(),
        }
    });
    cx.simulate_resize(size(px(600.), px(200.)));
    let (quads, scale, win_w, line_left_logical, line_width, wash_start, wash_end) =
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
            let st = state.borrow();
            let shown = &st.visible()[0];
            let prepared = shown.prepared.as_ref().unwrap();
            let (ws, we) = prepared.washes[0];
            (
                window.painted_quads(),
                window.scale_factor(),
                f32::from(window.viewport_size().width),
                f32::from(st.drawn.bounds.origin.x) + st.drawn.layout.name.x,
                f32::from(prepared.name.line().width),
                f32::from(ws),
                f32::from(we),
            )
        });
    let expected_phys_left = (win_w - (line_left_logical + line_width) + wash_start) * scale;
    let expected_phys_width = (wash_end - wash_start) * scale;
    let hit = quads.iter().find(|q| {
        (q.bounds.origin.x.0 - expected_phys_left).abs() <= scale
            && (q.bounds.size.width.0 - expected_phys_width).abs() <= scale
    });
    assert!(
        hit.is_some(),
        "expected RTL list wash at x={expected_phys_left:.2} w={expected_phys_width:.2}; quads={:?}",
        quads.iter().map(|q| q.bounds).collect::<Vec<_>>()
    );
}

struct TestFocus(usize);

impl FocusFacts for TestFocus {
    fn cursor(&self) -> usize {
        self.0
    }
    fn selected(&self, _: usize) -> bool {
        false
    }
}

struct GridRtlHarness {
    held: Rc<Held>,
    state: Rc<RefCell<GridState>>,
    query: gpui::SharedString,
    cursor: usize,
}

impl Render for GridRtlHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut view = GridView::new(Metrics::board(), (400., 220.));
        view.visible = true;
        let overlay = Overlay {
            query: self.query.clone(),
            ..Overlay::default()
        };
        div().size_full().child(GridElement::new(
            self.held.clone(),
            None,
            view,
            Rc::new(TestFocus(self.cursor)),
            Rc::new(Plain),
            overlay,
            self.state.clone(),
        ))
    }
}

#[gpui::test]
fn rtl_grid_match_highlight_lands_on_matched_glyphs(cx: &mut TestAppContext) {
    let face = Typeface::omarchy_default();
    let state = Rc::new(RefCell::new(GridState::new(face.font)));
    let held = Rc::new(Held {
        listing: 1,
        total: 2,
        start: 0,
        rows: vec![regular_row("Projects"), regular_row("Other")],
    });
    let (_view, mut cx) = cx.add_window_view(|window, _| {
        window.set_scale_factor(1.);
        window.set_layout_mirrored(true);
        GridRtlHarness {
            held,
            state: state.clone(),
            query: "re".into(),
            cursor: 1,
        }
    });
    cx.simulate_resize(size(px(400.), px(220.)));
    let (quads, scale, win_w, line_left, line_w, wash_offset, wash_w) = cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let st = state.borrow();
        let drawn = &st.drawn()[0];
        let tile = drawn.tile.as_ref().unwrap();
        let line = &tile.lines[0];
        let line_x = drawn.caption.x + (drawn.caption.width - line.centred) / 2.;
        let wash = drawn.washes.as_ref().unwrap()[0];
        (
            window.painted_quads(),
            window.scale_factor(),
            f32::from(window.viewport_size().width),
            line_x,
            f32::from(line.run.line().width),
            drawn.caption.x + wash.x - line_x,
            wash.width,
        )
    });
    let expected_phys_left = (win_w - (line_left + line_w) + wash_offset) * scale;
    let expected_phys_width = wash_w * scale;
    let hit = quads.iter().find(|q| {
        (q.bounds.origin.x.0 - expected_phys_left).abs() <= scale
            && (q.bounds.size.width.0 - expected_phys_width).abs() <= scale
    });
    assert!(
        hit.is_some(),
        "expected RTL grid wash at x={expected_phys_left:.2} w={wash_w:.2}; quads={:?}",
        quads.iter().map(|q| q.bounds).collect::<Vec<_>>()
    );
}

#[gpui::test]
fn rtl_grid_two_line_caption_first_line_centers_without_left_clip(cx: &mut TestAppContext) {
    let face = Typeface::omarchy_default();
    let state = Rc::new(RefCell::new(GridState::new(face.font)));
    let held = Rc::new(Held {
        listing: 1,
        total: 2,
        start: 0,
        rows: vec![
            regular_row("A very long file name somewhere.txt"),
            regular_row("Annual report 2026.pdf"),
        ],
    });
    let (_view, mut cx) = cx.add_window_view(|window, _| {
        window.set_scale_factor(1.);
        window.set_layout_mirrored(true);
        GridRtlHarness {
            held,
            state: state.clone(),
            query: "".into(),
            cursor: 0,
        }
    });
    cx.simulate_resize(size(px(400.), px(220.)));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let win_w = f32::from(window.viewport_size().width);
        let st = state.borrow();
        for drawn in st.drawn() {
            let tile = drawn.tile.as_ref().unwrap();
            assert_eq!(tile.lines.len(), 2, "expected 2 lines for {}", tile.name);
            let cap_phys_left = win_w - (drawn.caption.x + drawn.caption.width);
            let cap_phys_right = win_w - drawn.caption.x;
            for (idx, line) in tile.lines.iter().enumerate() {
                let run_w = f32::from(line.run.line().width);
                assert!(
                    (run_w - line.centred).abs() < 0.01,
                    "{} line {idx}: trailing space must not inflate run width ({run_w} vs {})",
                    tile.name,
                    line.centred
                );
                let logical_x = drawn.caption.x + (drawn.caption.width - line.centred) / 2.;
                let phys_left = win_w - (logical_x + run_w);
                let phys_right = win_w - logical_x;
                let left_margin = phys_left - cap_phys_left;
                let right_margin = cap_phys_right - phys_right;
                assert!(
                    (left_margin - right_margin).abs() <= 0.5,
                    "{} line {idx}: off-center in RTL (left_margin={left_margin:.2}, right_margin={right_margin:.2})",
                    tile.name
                );
                assert!(
                    phys_left >= cap_phys_left - 0.5,
                    "{} line {idx}: clipped on left in RTL (phys_left={phys_left:.2} < {cap_phys_left:.2})",
                    tile.name
                );
            }
        }
    });
}
