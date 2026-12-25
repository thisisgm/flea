//! Pointer input the shield hands the card: the viewport's bars and pan, then the ground's policy.
use super::*;

impl QuickLook {
    /// One pointer event the shield already consumed: the viewport's wheel, lane and knob first, then the ground's policy.
    pub fn pointer(&mut self, hand: Hand, window: gpui::Size<Pixels>, cx: &mut Context<Self>) {
        if self.subject.is_none() {
            return;
        }
        let Hand {
            pointer,
            at,
            inside,
            wheel,
            held,
            control,
            pinch,
            card,
        } = hand;
        match pointer {
            Pointer::Release { .. } => {
                let held = self.pressed.take().is_some();
                if self.scroll.release() || held {
                    cx.notify();
                }
            }
            Pointer::Move => {
                let (changed, dragged) = self.scroll.hover(at, held);
                if let Some(axis) = dragged {
                    self.hold(axis, cx);
                }
                for axis in self.scroll.pan_to(at) {
                    self.hold(axis, cx);
                }
                if changed {
                    cx.notify();
                }
            }
            Pointer::Press {
                button: Button::Left,
                ..
            } if self.revealed && inside => {
                if let Some(axis) = self.scroll.press(at) {
                    self.hold(axis, cx);
                } else if self.zoom > 1. {
                    // PreviewImage.qml's Flickable: a zoomed picture pans under a drag.
                    self.scroll.grab(at);
                }
            }
            Pointer::Pinch if self.revealed => {
                if let Some((phase, delta)) = pinch {
                    self.picture_pinch(phase, delta, at, card, window, cx);
                }
            }
            Pointer::Wheel if self.revealed => {
                let zoomed = control && self.ctrl_zoom;
                if let Some(delta) =
                    wheel.filter(|&d| !(zoomed && self.picture_wheel(d, at, card, window, cx)))
                {
                    let row_height = match self.subject.as_ref().map(|subject| &subject.body) {
                        Some(Body::Text { .. }) => Some(self.scale.of(look::TEXT_LINE).into()),
                        Some(Body::Diff { .. }) => Some(self.scale.of(look::DIFF_LINE).into()),
                        _ => None,
                    };
                    for axis in self.scroll.wheel(at, delta, row_height) {
                        self.hold(axis, cx);
                    }
                }
            }
            _ => {}
        }
        let ground_inside = self.expanded_image_hit_inside(inside, at, card);
        match self
            .ground
            .handle(pointer, ground_inside, self.revealed || self.waiting_due)
        {
            Effect::Swallow => {}
            Effect::Reveal => self.reveal(cx),
            Effect::RevealStrip => self.reveal_strip(cx),
            Effect::Close => self.close(cx),
        }
    }

    /// The view moved on an axis: its bar shows now and leaves HOLD_MS after the last move.
    fn hold(&mut self, axis: Axis, cx: &mut Context<Self>) {
        let generation = self.scroll.moved(axis);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(
                    flea::ui_logic_preview_core::scroll::HOLD_MS,
                ))
                .await;
            let _ = this.update(cx, |ql, cx| {
                if ql.scroll.settle(axis, generation) {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
