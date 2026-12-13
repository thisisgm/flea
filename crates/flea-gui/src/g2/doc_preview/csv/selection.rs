use super::{cells::HEADER, CsvView, DrawCell};
use crate::g2::doc_preview::{
    code::selection_source::read,
    selection::{Chunk, Position, Span},
};
use flea::ui_logic_doc_preview::{code_view::BYTE_GATE, csv, csv_feed};
use gpui::{
    div, point, px, size, App, AppContext, Bounds, ContentMask, Context, CursorStyle, Div, Hsla,
    InteractiveElement, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Styled, Window,
};
use std::sync::Arc;

impl CsvView {
    pub(super) fn selection_layout(&mut self, bounds: Bounds<Pixels>) {
        self.selection.spans.clear();
        self.selection.contiguous = true;
        let g = self.feed.geometry;
        let top = bounds.top() + px(g.head_height as f32);
        let clip = Bounds::from_corners(point(bounds.left(), top), bounds.bottom_right());
        for (record, y, cells, clip) in std::iter::once((
            HEADER,
            bounds.top() + px(g.head_pad_y as f32),
            self.head.as_slice(),
            bounds,
        ))
        .chain(self.rows.iter().map(|row| {
            (
                row.record,
                bounds.top() + px(row.top + g.body_pad_y as f32),
                row.cells.as_slice(),
                clip,
            )
        })) {
            for cell in cells {
                let (at, band) = cell.ink_at(bounds.left(), y);
                let ink = Bounds::new(
                    point(at.x, y),
                    size(cell.run.line().width.max(px(1.)), band.size.height),
                );
                self.selection.span(
                    record - 1,
                    cell.start,
                    &cell.run,
                    ink,
                    clip.intersect(&band),
                );
            }
        }
    }

    pub(super) fn paint_cell(
        &self,
        (record, left, top): (usize, Pixels, Pixels),
        cell: &DrawCell,
        color: Hsla,
        window: &mut Window,
        cx: &App,
    ) {
        let (mut at, clip) = cell.ink_at(left, top);
        at.y = window.pixel_snap(at.y);
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            let _ = window.paint_glyph_run(at, &cell.run, color);
            let line = cell.run.line();
            let bounds = Bounds::new(point(at.x, top), size(line.width, clip.size.height));
            self.selection.draw_span(
                &Span {
                    chunk: record - 1,
                    start: cell.start,
                    len: line.len,
                    bounds,
                    line: Arc::clone(line),
                    clip: bounds.intersect(&clip),
                    reach: bounds.right(),
                    end_byte: None,
                },
                &cell.run,
                at,
                color,
                window,
                cx,
            );
        });
    }

    fn add_record(&mut self, id: usize) {
        if let Some(cells) = cells(&self.feed.table, id) {
            self.selection
                .chunks
                .entry(id)
                .or_insert_with(|| row(cells));
        }
    }

    fn finish_range(&mut self, cx: &mut Context<Self>) {
        let Some(range) = self.selection.range() else {
            return;
        };
        for id in range.start.chunk..=range.end.chunk {
            self.add_record(id);
        }
        let missing = (range.start.chunk..=range.end.chunk)
            .any(|id| !self.selection.chunks.contains_key(&id));
        if !missing {
            self.selection.set_pending(false);
            self.selection.complete_copy(cx);
        } else if !self.path.is_empty() && self.selection_read.is_none() {
            self.selection.set_pending(true);
            let path = self.path.clone();
            let delim = self.feed.delim;
            let job = cx.background_spawn(async move {
                let text = read(&path, BYTE_GATE)?;
                let (held, total) = csv_feed::plain_held(&text);
                let table = csv::table(&held, total, delim);
                Some(table)
            });
            self.selection_read = Some(cx.spawn(async move |this, cx| {
                let table = job.await;
                let _ = this.update(cx, |view, cx| {
                    view.selection_read = None;
                    if let (Some(table), Some(range)) = (table, view.selection.range()) {
                        for id in range.start.chunk..=range.end.chunk {
                            if let Some(cells) = cells(&table, id) {
                                view.selection
                                    .chunks
                                    .entry(id)
                                    .or_insert_with(|| row(cells));
                            }
                        }
                    }
                    view.selection.set_pending(false);
                    view.selection.complete_copy(cx);
                    cx.notify();
                });
            }));
        }
    }

    pub(crate) fn select_all_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.feed.table.header.is_some() {
            self.selection.all(
                Position {
                    chunk: self.feed.body_rows(),
                    byte: usize::MAX,
                },
                window,
                cx,
            );
            self.selection.arm(window, cx, Self::select_all_text);
            self.finish_range(cx);
            cx.notify();
        }
    }

    pub(super) fn selectable(&self, cx: &mut Context<Self>) -> Div {
        let release = |view: &mut Self, cx: &mut Context<Self>| {
            if view.selection.dragging() {
                view.finish_range(cx);
                view.selection.release(cx);
            }
        };
        div()
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, window, cx| {
                    if let Some(hit) = view.selection.hit(event.position) {
                        view.add_record(hit.chunk);
                    }
                    view.selection.press(event, event.position, window, cx);
                    view.selection.arm(window, cx, Self::select_all_text);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|view, event: &MouseMoveEvent, window, cx| {
                if view.selection.dragging() && event.pressed_button == Some(MouseButton::Left) {
                    if let Some(hit) = view.selection.hit(event.position) {
                        view.add_record(hit.chunk);
                    }
                    view.selection.motion(event.position, window, cx);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |view, _, _, cx| release(view, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |view, _, _, cx| release(view, cx)),
            )
            .on_mouse_down_out(cx.listener(|view, event: &MouseDownEvent, _, cx| {
                if event.button == MouseButton::Left {
                    view.selection.clear_range();
                    cx.notify();
                }
            }))
    }
}

fn cells(table: &csv::Table, id: usize) -> Option<&[String]> {
    if id == 0 {
        table.header.as_deref()
    } else {
        table.at_record(id + 1).map(|line| line.cells.as_slice())
    }
}

fn row(cells: &[String]) -> Chunk {
    let mut text = cells.join("\t");
    text.push('\n');
    Chunk::literal(text)
}

#[test]
fn csv_drag_copy_all_and_sheet_change_use_tsv_bytes() {
    use super::super::selection::tests::mounted::{clipboard, drag_points, endpoints, run};
    use crate::g2::doc_preview::csv::{TableFace, TablePalette};
    run(
        |_, cx| {
            let ink = crate::palette::Theme::default().foreground;
            let mut view = CsvView::new(
                true,
                TableFace {
                    font: gpui::font("monospace"),
                    caption: px(12.),
                    line: 16.,
                    row_padding_x: 6.,
                    hairline: 1.,
                },
                TablePalette {
                    foreground: ink,
                    bright: ink,
                    muted: ink,
                },
            );
            view.set_text("Sheet.tsv", "Name\tCount\nalpha\t12\nbeta\t34\n", cx);
            view
        },
        |view, cx| {
            let (start, end) = view.read_with(cx, |view, _| endpoints(&view.selection));
            drag_points(start, end, cx);
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(
                clipboard(cx).as_deref(),
                Some("Name\tCount\nalpha\t12\nbeta\t34")
            );
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(
                clipboard(cx).as_deref(),
                Some("Name\tCount\nalpha\t12\nbeta\t34\n")
            );
            cx.simulate_keystrokes("escape");
            view.read_with(cx, |view, _| assert!(view.selection.range().is_none()));
            drag_points(start, end, cx);
            view.update(cx, |view, cx| view.set_text("Other.tsv", "different\n", cx));
            view.read_with(cx, |view, _| assert!(view.selection.range().is_none()));
        },
    );
}
