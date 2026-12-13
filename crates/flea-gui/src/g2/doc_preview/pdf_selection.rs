use super::{
    poppler::PageText,
    render::Reply,
    selection::{Chunk, Position, Selection, TO_END},
    PdfView,
};
use gpui::{Bounds, Context, MouseDownEvent, Pixels, Point, Window};
use std::collections::BTreeSet;

#[path = "pdf_selection_geometry.rs"]
mod geometry;
use geometry::Geometry;
#[path = "pdf_selection_input.rs"]
mod input;
#[cfg(test)]
use {
    super::poppler::Rectangle,
    geometry::rect_on_page,
    gpui::{point, Hsla},
};

const COPY_BYTES: usize = 8 * 1024 * 1024;
const COPY_PAGES: usize = 4096;

#[derive(Default)]
pub(super) struct PdfSelection {
    selection: Selection,
    pages: Geometry,
    next_page: Option<usize>,
    copy_bytes: usize,
    visible_geometry: [Option<usize>; 4],
    requested: BTreeSet<usize>,
    frame: Bounds<Pixels>,
    press: Option<Press>,
    replay: Option<(Point<Pixels>, bool)>,
}

struct Press {
    event: MouseDownEvent,
    page: usize,
    moved: Option<Point<Pixels>>,
    released: bool,
}

impl PdfView {
    /// One renderer reply, applied on the foreground outside any window's update, so what it releases leaves every atlas now.
    pub fn apply(&mut self, reply: Reply, cx: &mut Context<Self>) {
        if let Reply::Text { doc, page, text } = reply {
            if self.surface.doc == Some(doc) {
                self.text_answered(page, text, cx);
            }
            return;
        }
        let now = self.now(cx);
        self.surface.reply(reply, now);
        for image in self.surface.cache.take_released() {
            cx.drop_image(image, None);
        }
        self.flush(cx);
        cx.notify();
    }

    fn text_answered(&mut self, page: usize, text: Option<PageText>, cx: &mut Context<Self>) {
        if !self.text.requested.remove(&page) {
            return;
        }
        let visible = self.text_page_visible(page);
        if let Some(PageText {
            mut text,
            points,
            boxes,
        }) = text
        {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            text.shrink_to_fit();
            let previous = self
                .text
                .selection
                .chunks
                .get(&page)
                .map_or(0, |chunk| chunk.raw.capacity());
            let bytes = self.text.copy_bytes - previous + text.capacity();
            if bytes > COPY_BYTES || self.text.selection.chunks.len() >= COPY_PAGES && previous == 0
            {
                self.text.abort_copy();
            } else {
                self.text.copy_bytes = bytes;
                self.text
                    .selection
                    .chunks
                    .insert(page, Chunk::literal(text));
                if visible {
                    self.text.pages.insert(page, points, boxes);
                }
            }
        } else if self.text.selection.chunks.len() < COPY_PAGES {
            self.text
                .selection
                .chunks
                .entry(page)
                .or_insert_with(|| Chunk::literal(String::new()));
            if visible {
                self.text.pages.insert(page, (1., 1.), Vec::new());
            }
        } else {
            self.text.abort_copy();
        }
        if !self.text.selection.dragging()
            && (self.text.next_page.is_some() || self.text.selection.waiting())
        {
            self.finish_text(cx);
        }
        cx.notify();
    }

    fn text_page_visible(&self, page: usize) -> bool {
        if self.surface.continuous {
            self.drawn_pages().any(|(drawn, _, _)| drawn == page)
        } else {
            self.surface.drawn_page() == page
        }
    }

    fn request_text(&mut self, page: usize) {
        if let Some(doc) = self.surface.doc {
            if self.text.requested.insert(page) {
                self.renderer.text(doc, page);
            }
        }
    }

    fn finish_text(&mut self, cx: &mut Context<Self>) {
        if self.text.requested.is_empty() {
            if let (Some(next), Some(range)) = (self.text.next_page, self.text.selection.range()) {
                let mut page = next;
                while page <= range.end.chunk && self.text.selection.chunks.contains_key(&page) {
                    page += 1;
                }
                self.text.next_page = (page <= range.end.chunk).then_some(page);
                if self.text.next_page.is_some() {
                    self.request_text(page);
                }
            }
        }
        self.text
            .selection
            .set_pending(!self.text.requested.is_empty());
        if self.text.requested.is_empty() {
            self.text.selection.complete_copy(cx);
            let mut pages = std::mem::take(&mut self.text.pages);
            pages.retain(|page| self.text_page_visible(page));
            self.text.pages = pages;
        }
    }

    fn settle_text(&mut self, cx: &mut Context<Self>) {
        self.text.selection.contiguous = true;
        self.text.next_page = self.text.selection.range().map(|range| range.start.chunk);
        self.finish_text(cx);
    }

    fn arm_text(&self, window: &Window, cx: &mut Context<Self>) {
        self.text.selection.arm(window, cx, Self::select_all_text);
        self.text
            .selection
            .arm_clear(window, cx, |view| view.text.clear());
    }

    pub(crate) fn select_all_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = self.surface.page_count().checked_sub(1) {
            self.text.press = None;
            self.text.replay = None;
            self.text.selection.all(
                Position {
                    chunk: last,
                    byte: TO_END,
                },
                window,
                cx,
            );
            self.arm_text(window, cx);
            self.settle_text(cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
#[path = "pdf_selection_tests.rs"]
mod tests;
