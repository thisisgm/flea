use super::{
    poppler::ExtractedText,
    render::Reply,
    selection::{Chunk, Position, Selection, TO_END},
    PdfView,
};
use gpui::{Bounds, Context, MouseDownEvent, Pixels, Point, Window};
use std::collections::BTreeSet;

#[path = "pdf_selection_geometry.rs"]
mod geometry;
use geometry::{Admission, Geometry};
#[path = "pdf_selection_input.rs"]
mod input;
#[cfg(test)]
use {
    super::poppler::{PageText, Rectangle},
    geometry::rect_on_page,
    gpui::{point, Hsla},
};

const BYTES_PER_MIB: usize = 1024 * 1024;
const COPY_BYTES: usize = 8 * BYTES_PER_MIB;
const COPY_PAGES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CopyLimit {
    Bytes,
    Pages,
    Unreadable,
}

impl CopyLimit {
    fn message(self, catalog: &flea::i18n::I18n) -> String {
        match self {
            Self::Bytes => catalog.tr_args(
                "document.pdf_copy_bytes_limit",
                &[&(COPY_BYTES / BYTES_PER_MIB).to_string()],
            ),
            Self::Unreadable => catalog.tr("document.pdf_unreadable"),
            Self::Pages => {
                catalog.tr_args("document.pdf_copy_pages_limit", &[&COPY_PAGES.to_string()])
            }
        }
    }
}

#[derive(Default)]
pub(super) struct PdfSelection {
    selection: Selection,
    pages: Geometry,
    next_page: Option<usize>,
    copy_bytes: usize,
    copy_limited: Option<CopyLimit>,
    visible_geometry: [Option<usize>; geometry::PAGES],
    drawn_geometry: [Option<usize>; geometry::PAGES],
    deferred_geometry: BTreeSet<usize>,
    oversized_geometry: BTreeSet<usize>,
    requested: BTreeSet<usize>,
    frame: Bounds<Pixels>,
    press: Option<Press>,
    replay: Option<(Point<Pixels>, bool)>,
    stationary_press: Option<Point<Pixels>>,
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

    fn text_answered(&mut self, page: usize, text: ExtractedText, cx: &mut Context<Self>) {
        if !self.text.requested.remove(&page) {
            return;
        }
        let (mut text, points, boxes) = match text {
            ExtractedText::Text(mut page) => {
                if !page.text.ends_with('\n') {
                    page.text.push('\n');
                }
                (page.text, page.points, page.boxes)
            }
            ExtractedText::Empty => (String::new(), (1., 1.), Vec::new()),
            ExtractedText::OverLimit | ExtractedText::Failed => {
                let limit = match text {
                    ExtractedText::OverLimit => CopyLimit::Bytes,
                    _ => CopyLimit::Unreadable,
                };
                if self.page_active_for_selection(page) {
                    self.abort_copy(limit, cx);
                } else {
                    self.finish_text_reply(cx);
                }
                cx.notify();
                return;
            }
        };
        text.shrink_to_fit();
        let previous = self.text.selection.chunks.get(&page);
        let bytes = self.text.copy_bytes - previous.map_or(0, |chunk| chunk.raw.capacity())
            + text.capacity();
        let limit = if bytes > COPY_BYTES {
            Some(CopyLimit::Bytes)
        } else if self.text.selection.chunks.len() >= COPY_PAGES && previous.is_none() {
            Some(CopyLimit::Pages)
        } else {
            None
        };
        if let Some(limit) = limit {
            self.abort_copy(limit, cx);
        } else {
            self.text.copy_bytes = bytes;
            self.text
                .selection
                .chunks
                .insert(page, Chunk::literal(text));
            let visible = self.sync_drawn_geometry();
            let press = self.text.press.as_ref().is_some_and(|press| {
                press.page == page && Self::text_page_visible(&self.surface, page)
            });
            let drag = self.text.replay.is_some_and(|(at, _)| {
                self.displayed_text_page(at)
                    .is_some_and(|(target, _)| target == page)
            });
            if visible.contains(&Some(page)) || press || drag {
                let surface = &self.surface;
                match self.text.pages.insert(
                    page,
                    points,
                    boxes,
                    |id| Self::text_page_visible(surface, id),
                    (press || drag).then_some(&mut self.text.deferred_geometry),
                ) {
                    Admission::Stored => {}
                    Admission::Deferred => {
                        self.text.deferred_geometry.insert(page);
                    }
                    Admission::Oversized => {
                        self.text.oversized_geometry.insert(page);
                        if press {
                            self.text.press = None;
                            self.cancel_text_press(cx);
                        }
                        if drag
                            && self
                                .text
                                .replay
                                .take()
                                .is_some_and(|(_, released)| released)
                        {
                            self.finish_text_drag(cx);
                        }
                    }
                }
            }
        }
        self.finish_text_reply(cx);
        cx.notify();
    }

    fn page_active_for_selection(&self, page: usize) -> bool {
        let in_range = self
            .text
            .selection
            .range()
            .is_some_and(|range| (range.start.chunk..=range.end.chunk).contains(&page));
        let for_press = self
            .text
            .press
            .as_ref()
            .is_some_and(|press| press.page == page);
        let for_replay = self.text.replay.is_some_and(|(at, _)| {
            self.displayed_text_page(at)
                .is_some_and(|(target, _)| target == page)
        });
        in_range || for_press || for_replay
    }

    fn finish_text_reply(&mut self, cx: &mut Context<Self>) {
        if !self.text.selection.dragging()
            && self.text.press.is_none()
            && self.text.replay.is_none()
            && self.text.copy_limited.is_none()
            && (self.text.next_page.is_some() || self.text.selection.waiting())
        {
            self.finish_text(cx);
        }
    }

    fn abort_copy(&mut self, limit: CopyLimit, cx: &mut Context<Self>) {
        self.text.keep_geometry_text();
        self.text.next_page = None;
        self.text.press = None;
        self.text.replay = None;
        self.text.stationary_press = None;
        self.text.requested.clear();
        let selected = self.text.selection.range().is_some();
        self.text.selection.block_copy();
        if selected && self.text.copy_limited.replace(limit).is_none() {
            self.repeat_copy_limit(cx);
        }
    }

    fn repeat_copy_limit(&mut self, cx: &mut Context<Self>) {
        if let Some(limit) = self.text.copy_limited {
            self.selection_footer
                .say_owned(move |catalog| limit.message(catalog), cx);
        }
    }

    pub(super) fn clear_copy_limit(&mut self, cx: &mut Context<Self>) {
        if self.text.copy_limited.take().is_some() {
            self.selection_footer.clear_owned(cx);
        }
    }

    pub(super) fn clear_text(&mut self, cx: &mut Context<Self>) {
        self.clear_copy_limit(cx);
        self.text.clear();
    }

    fn sync_drawn_geometry(&mut self) -> [Option<usize>; geometry::PAGES] {
        let visible = self.visible_text_pages();
        if self.text.drawn_geometry != visible {
            self.text.drawn_geometry = visible;
            self.text.deferred_geometry.clear();
            self.text.oversized_geometry.clear();
            self.text.visible_geometry = [None; geometry::PAGES];
        }
        visible
    }

    fn request_geometry(&mut self, page: usize) -> bool {
        if self.text.deferred_geometry.contains(&page)
            || self.text.oversized_geometry.contains(&page)
        {
            return false;
        }
        self.request_text(page);
        self.text.requested.contains(&page)
    }

    fn request_target_geometry(&mut self, page: usize) -> bool {
        self.text.deferred_geometry.remove(&page);
        self.request_geometry(page)
    }

    fn visible_text_pages(&self) -> [Option<usize>; geometry::PAGES] {
        let mut pages = [None; geometry::PAGES];
        if self.surface.continuous {
            for (slot, (page, _, _)) in pages.iter_mut().zip(self.drawn_pages()) {
                *slot = Some(page);
            }
        } else {
            pages[0] = Some(self.surface.drawn_page());
        }
        pages
    }

    fn text_page_visible(surface: &super::surface::Surface, page: usize) -> bool {
        if surface.continuous {
            Self::drawn_stack_pages(surface).any(|(drawn, _, _)| drawn == page)
        } else {
            surface.drawn_page() == page && surface.single_image().is_some()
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
            pages.retain(|page| Self::text_page_visible(&self.surface, page));
            self.text.pages = pages;
        }
    }

    fn settle_text(&mut self, cx: &mut Context<Self>) {
        self.text.selection.contiguous = true;
        self.text.next_page = self.text.selection.range().map(|range| range.start.chunk);
        self.finish_text(cx);
    }

    pub(super) fn cancel_text_press(&mut self, cx: &mut Context<Self>) {
        self.text.selection.cancel_copy_gesture();
        if self.text.selection.range().is_some() {
            self.settle_text(cx);
        }
    }

    fn arm_text(&self, window: &Window, cx: &mut Context<Self>) {
        self.text.selection.arm(window, cx, Self::select_all_text);
        self.text
            .selection
            .arm_actions(window, cx, Self::clear_text, Self::repeat_copy_limit);
    }

    pub(crate) fn select_all_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = self.surface.page_count().checked_sub(1) {
            self.clear_copy_limit(cx);
            self.text.selection.unblock_copy();
            self.text.press = None;
            self.text.replay = None;
            self.text.stationary_press = None;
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
impl PdfView {
    pub(crate) fn test_reply_copy_page(
        &mut self,
        page: usize,
        bytes: usize,
        cx: &mut Context<Self>,
    ) {
        assert!(
            self.text.requested.contains(&page),
            "missing request for {page}"
        );
        let text = if bytes == 0 {
            ExtractedText::Empty
        } else {
            ExtractedText::Text(PageText {
                text: "x".repeat(bytes),
                points: (1., 1.),
                boxes: Vec::new(),
            })
        };
        self.text_answered(page, text, cx);
    }
}

#[cfg(test)]
#[path = "pdf_selection_tests.rs"]
mod tests;
