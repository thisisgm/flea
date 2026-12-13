use super::{
    poppler::{PageText, Rectangle},
    render::Reply,
    selection::{Chunk, Position, Selection},
    PdfView,
};
use gpui::{
    div, fill, point, px, Bounds, ContentMask, Context, CursorStyle, Div, Hsla, InteractiveElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Styled, Window,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct PdfSelection {
    selection: Selection,
    pages: BTreeMap<usize, Option<PageText>>,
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

fn rect_on_page(
    page: Bounds<Pixels>,
    points: (f64, f64),
    rect: Rectangle,
) -> Option<Bounds<Pixels>> {
    let Rectangle { x1, y1, x2, y2 } = rect;
    if ![x1, y1, x2, y2].into_iter().all(f64::is_finite) {
        return None;
    }
    let x =
        |value: f64| page.left() + page.size.width * (value.clamp(0., points.0) / points.0) as f32;
    let y =
        |value: f64| page.top() + page.size.height * (value.clamp(0., points.1) / points.1) as f32;
    let bounds = Bounds::from_corners(
        point(x(x1.min(x2)), y(y1.min(y2))),
        point(x(x1.max(x2)), y(y1.max(y2))),
    );
    (bounds.size.width > px(0.) && bounds.size.height > px(0.)).then_some(bounds)
}

fn characters(
    text: &PageText,
    rect: Bounds<Pixels>,
) -> impl Iterator<Item = (usize, usize, Bounds<Pixels>)> + '_ {
    text.text
        .char_indices()
        .zip(&text.boxes)
        .filter_map(move |((byte, ch), &b)| {
            Some((
                byte,
                byte + ch.len_utf8(),
                rect_on_page(rect, text.points, b)?,
            ))
        })
}

impl PdfSelection {
    pub(super) fn clear(&mut self) {
        self.selection.clear_range();
        self.press = None;
        self.replay = None;
    }

    pub(super) fn paint(
        &self,
        page: usize,
        rect: Bounds<Pixels>,
        accent: Hsla,
        window: &mut Window,
    ) {
        let (Some(range), Some(Some(text))) = (self.selection.range(), self.pages.get(&page))
        else {
            return;
        };
        if page < range.start.chunk || page > range.end.chunk {
            return;
        }
        window.with_content_mask(
            Some(ContentMask {
                bounds: rect.intersect(&self.frame),
            }),
            |window| {
                for (from, to, bounds) in characters(text, rect) {
                    if self.selection.part(page, from, to - from).is_some() {
                        window.paint_quad(fill(bounds, accent.opacity(0.24)));
                    }
                }
            },
        );
    }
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
        if let Some(text) = &text {
            let mut raw = text.text.clone();
            if !raw.ends_with('\n') {
                raw.push('\n');
            }
            self.text.selection.chunks.insert(page, Chunk::literal(raw));
        }
        self.text.pages.insert(page, text);
        if !self.text.selection.dragging() {
            self.finish_text(cx);
        }
        cx.notify();
    }

    fn request_text(&mut self, page: usize) {
        if let Some(doc) = self.surface.doc {
            if !self.text.pages.contains_key(&page) && self.text.requested.insert(page) {
                self.renderer.text(doc, page);
            }
        }
    }

    fn finish_text(&mut self, cx: &mut Context<Self>) {
        let Some(range) = self.text.selection.range() else {
            return;
        };
        if self.text.requested.is_empty() {
            if let Some(page) = (range.start.chunk..=range.end.chunk)
                .find(|page| !self.text.pages.contains_key(page))
            {
                self.request_text(page);
            }
        }
        self.text
            .selection
            .set_pending(!self.text.requested.is_empty());
        self.text.selection.complete_copy(cx);
    }

    pub(crate) fn select_all_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = self.surface.page_count().checked_sub(1) {
            self.text.press = None;
            self.text.replay = None;
            self.text.selection.all(
                Position {
                    chunk: last,
                    byte: usize::MAX,
                },
                window,
                cx,
            );
            self.text.selection.arm(window, cx, Self::select_all_text);
            self.finish_text(cx);
            cx.notify();
        }
    }

    fn displayed_text_page(&self, at: Point<Pixels>) -> Option<(usize, Bounds<Pixels>)> {
        let bounds = self.text.frame;
        if self.surface.continuous {
            self.drawn_pages().find_map(|(page, top, height)| {
                let rect = Bounds::new(
                    bounds.origin + point(px(0.), px(top as f32)),
                    gpui::size(px(self.surface.width as f32), px(height as f32)),
                );
                rect.contains(&at).then_some((page, rect))
            })
        } else {
            let (x, y, w, h) = self.single_rect()?;
            let rect = Bounds::new(
                bounds.origin + point(px(x as f32), px(y as f32)),
                gpui::size(px(w as f32), px(h as f32)),
            );
            rect.contains(&at)
                .then_some((self.surface.drawn_page(), rect))
        }
    }

    fn text_hit(
        &self,
        page: usize,
        rect: Bounds<Pixels>,
        at: Point<Pixels>,
    ) -> Option<(Position, Position)> {
        let text = self.text.pages.get(&page)?.as_ref()?;
        let (from, to, bounds) = characters(text, rect).min_by_key(|&(_, _, b)| {
            let dx = (b.left() - at.x).max(at.x - b.right()).max(px(0.));
            let dy = (b.top() - at.y).max(at.y - b.bottom()).max(px(0.));
            (f32::from(dy).to_bits(), f32::from(dx).to_bits())
        })?;
        let caret = if at.x < bounds.center().x { from } else { to };
        Some((
            Position {
                chunk: page,
                byte: caret,
            },
            Position {
                chunk: page,
                byte: from,
            },
        ))
    }

    pub(super) fn layout_text(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.text.frame = bounds;
        let Some(press) = self.text.press.take() else {
            self.replay_text_motion(window, cx);
            return;
        };
        if !self.text.selection.engaged() {
            return;
        }
        if !self.text.pages.contains_key(&press.page) {
            self.text.press = Some(press);
            return;
        }
        let Some((page, rect)) = self.displayed_text_page(press.event.position) else {
            return;
        };
        if page != press.page {
            return;
        }
        self.apply_text_press(&press.event, page, rect, window, cx);
        if let Some(at) = press.moved {
            self.move_text(at, window, cx);
        }
        if press.released {
            self.release_text(cx);
        }
    }

    fn press_text(&mut self, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) {
        self.text.press = None;
        self.text.replay = None;
        let Some((page, rect)) = self.displayed_text_page(event.position) else {
            self.text.selection.clear_range();
            return;
        };
        if self.text.pages.contains_key(&page) {
            self.apply_text_press(event, page, rect, window, cx);
        } else {
            self.request_text(page);
            if !event.modifiers.shift || !self.text.selection.engaged() {
                self.text.selection.all(Position::default(), window, cx);
            }
            self.text.press = Some(Press {
                event: event.clone(),
                page,
                moved: None,
                released: false,
            });
        }
        self.text.selection.arm(window, cx, Self::select_all_text);
    }

    fn apply_text_press(
        &mut self,
        event: &MouseDownEvent,
        page: usize,
        rect: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((caret, character)) = self.text_hit(page, rect, event.position) {
            let word = (event.click_count == 2).then(|| self.text.selection.word(character));
            self.text.selection.press_at(event, caret, word, window, cx);
        } else {
            self.text.selection.clear_range();
        }
    }

    fn move_text(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        if let Some(press) = &mut self.text.press {
            press.moved = Some(at);
        } else if self.text.selection.dragging() {
            self.text.replay = Some((at, false));
            self.replay_text_motion(window, cx);
        }
    }

    fn replay_text_motion(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((at, released)) = self.text.replay.take() else {
            return;
        };
        if !self.text.selection.dragging() {
            return;
        }
        if let Some((page, rect)) = self.displayed_text_page(at) {
            if !self.text.pages.contains_key(&page) {
                self.request_text(page);
                self.text.replay = Some((at, released));
                return;
            }
            if let Some((caret, _)) = self.text_hit(page, rect, at) {
                self.text.selection.motion_at(caret, window, cx);
            }
        }
        if released {
            self.release_text(cx);
        }
    }

    fn release_text(&mut self, cx: &mut Context<Self>) {
        if let Some(press) = &mut self.text.press {
            press.released = true;
        } else if let Some((_, released)) = &mut self.text.replay {
            *released = true;
        } else {
            self.finish_text(cx);
            self.text.selection.release(cx);
        }
    }

    pub(super) fn text_input(cx: &mut Context<Self>) -> Div {
        div()
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, window, cx| {
                    view.press_text(event, window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|view, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && (view.text.press.is_some() || view.text.selection.dragging())
                {
                    view.move_text(event.position, window, cx);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _, _, cx| view.release_text(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _, _, cx| view.release_text(cx)),
            )
            .on_mouse_down_out(cx.listener(|view, event: &MouseDownEvent, _, cx| {
                if event.button == MouseButton::Left {
                    view.text.press = None;
                    view.text.selection.clear_range();
                    cx.notify();
                }
            }))
    }
}

#[cfg(test)]
#[path = "pdf_selection_tests.rs"]
mod tests;
