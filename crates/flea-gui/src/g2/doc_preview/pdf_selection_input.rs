use super::{PdfView, Position, Press};
use gpui::{
    div, point, px, Bounds, Context, CursorStyle, Div, InteractiveElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Styled, Window,
};

impl PdfView {
    pub(super) fn displayed_text_page(&self, at: Point<Pixels>) -> Option<(usize, Bounds<Pixels>)> {
        let bounds = self.text.frame;
        if !bounds.contains(&at) {
            return None;
        }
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
        let geometry = self.text.pages.get(page)?;
        let text = &self.text.selection.chunks.get(&page)?.raw;
        let (from, to, bounds) = geometry.characters(text, rect).min_by_key(|&(_, _, b)| {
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

    pub(in crate::g2::doc_preview) fn layout_text(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.text.frame = bounds;
        self.sync_drawn_geometry();
        let Some(press) = self.text.press.take() else {
            self.replay_text_motion(window, cx);
            self.refresh_selection_geometry();
            return;
        };
        if !self.text.selection.engaged() {
            return;
        }
        let Some((page, rect)) = self
            .displayed_text_page(press.event.position)
            .filter(|&(page, _)| page == press.page)
        else {
            self.cancel_text_press(cx);
            return;
        };
        if !self.text.pages.contains(press.page) {
            if self.request_geometry(page) {
                self.text.press = Some(press);
            } else {
                self.cancel_text_press(cx);
            }
            return;
        }
        self.apply_text_press(&press.event, page, rect, window, cx);
        if let Some(at) = press.moved {
            self.text.replay = Some((at, press.released));
            self.replay_text_motion(window, cx);
        } else if press.released {
            self.finish_text_drag(cx);
        }
    }

    fn refresh_selection_geometry(&mut self) {
        let Some(range) = self.text.selection.range() else {
            return;
        };
        if self.text.selection.dragging()
            || self.text.replay.is_some()
            || self.text.next_page.is_some()
            || self.text.copy_limited.is_some()
        {
            return;
        }
        let contains = |page: usize| (range.start.chunk..=range.end.chunk).contains(&page);
        let mut visible = self.text.drawn_geometry;
        for slot in &mut visible {
            *slot = slot.filter(|&page| contains(page));
        }
        if self.text.visible_geometry != visible {
            self.text.visible_geometry = visible;
            for page in visible.into_iter().flatten() {
                if !self.text.pages.contains(page) {
                    self.request_geometry(page);
                }
            }
        }
    }

    fn press_text(
        &mut self,
        event: &MouseDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let engaged = self.text.selection.engaged();
        self.clear_copy_limit(cx);
        self.sync_drawn_geometry();
        self.text.selection.unblock_copy();
        self.text.next_page = None;
        self.text.press = None;
        self.text.replay = None;
        self.text.stationary_press = None;
        let Some((page, rect)) = self.displayed_text_page(event.position) else {
            if engaged {
                self.clear_text(cx);
            }
            return engaged;
        };
        if !event.modifiers.shift || !engaged {
            self.text.keep_geometry_text();
        }
        if self.text.pages.contains(page) {
            self.text.selection.begin_copy_gesture();
            self.apply_text_press(event, page, rect, window, cx);
        } else if self.surface.doc.is_some() {
            if !event.modifiers.shift || !self.text.selection.engaged() {
                self.text.selection.all(Position::default(), window, cx);
            }
            self.text.selection.begin_copy_gesture();
            if self.request_target_geometry(page) {
                self.text.press = Some(Press {
                    event: event.clone(),
                    page,
                    moved: None,
                    released: false,
                });
            } else {
                self.cancel_text_press(cx);
            }
        }
        self.arm_text(window, cx);
        true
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
            let selection = &self.text.selection;
            let unit =
                selection.click_unit(event.click_count, character, || selection.word(character));
            self.text.stationary_press = Some(event.position);
            selection.press_at(event, caret, unit, window, cx);
        } else {
            self.text.selection.all(Position::default(), window, cx);
        }
    }

    fn move_text(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.displayed_text_page(at).is_none() {
            return false;
        }
        if let Some(press) = &mut self.text.press {
            if at == press.moved.unwrap_or(press.event.position) {
                return false;
            }
            press.moved = Some(at);
            return true;
        }
        if !self.text.selection.dragging() || self.text.stationary_press == Some(at) {
            return false;
        }
        self.text.replay = Some((at, false));
        self.replay_text_motion(window, cx);
        true
    }

    fn replay_text_motion(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((at, released)) = self.text.replay.take() else {
            return;
        };
        if !self.text.selection.dragging() {
            return;
        }
        self.text.stationary_press = None;
        if let Some((page, rect)) = self.displayed_text_page(at) {
            if !self.text.pages.contains(page) && self.request_target_geometry(page) {
                self.text.replay = Some((at, released));
                return;
            }
            if let Some((caret, _)) = self.text_hit(page, rect, at) {
                self.text.selection.motion_at(caret, window, cx);
            }
        }
        if released {
            self.finish_text_drag(cx);
        }
    }

    fn release_text(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let displayed = self.displayed_text_page(at).is_some();
        if let Some(press) = &mut self.text.press {
            press.released = true;
            if displayed && (press.moved.is_some() || at != press.event.position) {
                press.moved = Some(at);
            }
        } else if self.text.selection.dragging() {
            let target = if displayed {
                (self.text.replay.is_some() || self.text.stationary_press != Some(at)).then_some(at)
            } else {
                self.text.replay.map(|(waiting_at, _)| waiting_at)
            };
            if let Some(target) = target {
                self.text.replay = Some((target, true));
                self.replay_text_motion(window, cx);
            } else {
                self.finish_text_drag(cx);
            }
            cx.notify();
        }
    }

    pub(super) fn finish_text_drag(&mut self, cx: &mut Context<Self>) {
        self.text.stationary_press = None;
        if self.text.selection.dragging() {
            self.settle_text(cx);
            self.text.selection.release(cx);
        }
    }

    pub(in crate::g2::doc_preview) fn text_input(cx: &mut Context<Self>) -> Div {
        div()
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, window, cx| {
                    if view.press_text(event, window, cx) {
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|view, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && (view.text.press.is_some() || view.text.selection.dragging())
                    && view.move_text(event.position, window, cx)
                {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, event: &MouseUpEvent, window, cx| {
                    view.release_text(event.position, window, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, event: &MouseUpEvent, window, cx| {
                    view.release_text(event.position, window, cx)
                }),
            )
            .on_mouse_down_out(cx.listener(|view, event: &MouseDownEvent, _, cx| {
                if event.button == MouseButton::Left && view.text.selection.engaged() {
                    view.clear_text(cx);
                    cx.notify();
                }
            }))
    }
}
