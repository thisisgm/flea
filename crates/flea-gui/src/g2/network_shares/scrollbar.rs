//! The body keeps the document scroller visible for as long as the form overflows.
use super::{
    drawing::{BoxPaint, Drawn, Rect},
    view::NetworkView,
};
use crate::g2::quick_look_overlay::scroller::{Scroll, View};
use flea::ui_logic_preview_core::scroll;
use gpui::{point, px, size, Bounds, Context, MouseButton, MouseMoveEvent, Pixels, Point};

impl Drawn {
    pub(super) fn layout_bar(&mut self, view: &NetworkView, mut bar: Scroll) {
        let (Some(body), Some(card)) = (self.body(), self.card) else {
            return;
        };
        let height = f64::from(body.h);
        let content = height + f64::from(view.scroll_limit(self.body_height));
        if height <= 0. || !scroll::overflows(content, height) {
            return;
        }
        // The lane uses the card's trailing padding, outside the fields and eye.
        let width = card.w;
        bar.y = f64::from(view.scroll);
        bar.fit(View {
            bounds: Bounds::new(point(px(0.), px(body.y)), size(px(width), px(body.h))),
            content_w: f64::from(width),
            content_h: content,
            sideways: false,
        });
        self.bar = bar;
        let wide = bar.lane.is_some() || bar.drag.is_some();
        let (knob, alpha) = if bar.drag.is_some() {
            (scroll::KNOB_WIDE_PX, crate::controls::THUMB_PRESS)
        } else if wide {
            (scroll::KNOB_WIDE_PX, crate::controls::THUMB_HOVER)
        } else {
            (scroll::KNOB_REST_PX, crate::controls::THUMB)
        };
        let length = scroll::handle_length(height, content, height);
        let offset = scroll::handle_offset(bar.y, content, height, height);
        let p = view.palette;
        let mut paint = |rect, alpha, radius| {
            self.boxes.push(BoxPaint {
                field: None,
                rect,
                fill: p.foreground.opacity(alpha),
                border: p.foreground.opacity(0.),
                border_width: 0.,
                square_leading: false,
                edge: None,
                radius,
                clip: None,
            });
        };
        if let Some(lane) = bar.vertical_lane(false).filter(|_| wide) {
            let left = f32::from(lane.bounds.origin.x).max(body.x + body.w);
            paint(
                Rect {
                    x: left,
                    y: body.y,
                    w: (width - left).max(0.),
                    h: body.h,
                },
                scroll::TRACK_ALPHA,
                0.,
            );
        }
        paint(
            Rect {
                x: width - (scroll::KNOB_INSET_PX + knob) as f32,
                y: body.y + offset as f32,
                w: knob as f32,
                h: length as f32,
            },
            alpha,
            scroll::knob_radius(f64::from(p.radius), knob, length) as f32,
        );
    }

    fn bar_point(&self, at: Point<Pixels>) -> Point<Pixels> {
        let mut local = at - point(px(self.origin.0), px(self.origin.1));
        // At small text sizes the fixed lane can extend past the scaled gutter.
        if self.body().is_some_and(|b| local.x < px(b.x + b.w)) {
            local.x = px(-1.);
        }
        local
    }
}

impl NetworkView {
    pub(super) fn bar_press(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let mut drawn = self.drawn.borrow_mut();
        let at = drawn.bar_point(at);
        if drawn.bar.press(at).is_none() {
            return false;
        }
        self.scroll = drawn.bar.y as f32;
        self.hand_scrolled = true;
        drop(drawn);
        self.pressed = None;
        self.selecting = None;
        self.paint_changed(cx);
        true
    }

    pub(super) fn bar_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let mut drawn = self.drawn.borrow_mut();
        let at = drawn.bar_point(event.position);
        let held = event.pressed_button == Some(MouseButton::Left);
        let (changed, moved) = drawn.bar.hover(at, held);
        let captured = drawn.bar.drag.is_some();
        if moved.is_some() {
            self.scroll = drawn.bar.y as f32;
            self.hand_scrolled = true;
        }
        drop(drawn);
        if changed {
            self.paint_changed(cx);
        }
        captured
    }
}
