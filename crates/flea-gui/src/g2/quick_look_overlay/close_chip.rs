//! Exit controls for expanded images: a top-right close button and empty-ground hit testing.
use super::{
    bar::{accessible_control, click, mark},
    glyph::Glyph,
    look::{self, Look},
    Body, Hit, QuickLook,
};
use gpui::{
    div, point, prelude::*, px, size, AnyElement, Bounds, Context, MouseButton, Pixels, Point,
};

impl QuickLook {
    /// True when an expanded barless image or RAW card shows its floating close chip.
    pub(super) fn expanded_image_has_close(&self, body: Option<&Body>) -> bool {
        self.expanded
            && !self.name_bar.is_shown()
            && self.chrome_visible(Hit::Close)
            && body.is_some_and(|b| matches!(b, Body::Image { .. } | Body::Raw { .. }))
            && self.svg.as_ref().is_none_or(|svg| svg.refusal.is_none())
    }

    pub(super) fn expanded_close_size(&self) -> Pixels {
        px(look::bar_height(self.scale) - 2.).max(px(crate::controls::HIT_MIN))
    }

    /// Floating top-right close button shown on expanded barless images so full-bleed photos always have a visible exit.
    pub(super) fn expanded_image_close(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let focused = self.focused == Some(Hit::Close);
        let active_focus = focused && look.window_active;
        let side = self.expanded_close_size();
        let inset = self.scale.px(10.);
        let icon = self.scale.of(look::CHROME_MARK);
        let corner = px(crate::controls::control_radius(
            f32::from(look.control_corner),
            crate::controls::Radius::Standard,
        ));
        let (ground, hover, press, border_w, border_ink) = if active_focus {
            (
                look.controls.secondary_focus[0],
                look.controls.secondary_focus[1],
                look.controls.secondary_focus[2],
                px(crate::controls::EDGE),
                look.controls.focus,
            )
        } else {
            (
                look.controls.secondary[0].opacity(0.92),
                look.controls.secondary[1],
                look.controls.secondary[2],
                px(1.),
                look.muted_frame,
            )
        };
        let slot = div()
            .id("pv1-close")
            .debug_selector(|| "pv1-close".into())
            .absolute()
            .top(inset)
            .right(inset)
            .size(side)
            .rounded(corner)
            .bg(ground)
            .border(border_w)
            .border_color(border_ink)
            .flex()
            .items_center()
            .justify_center()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(press))
            .when(self.pressed == Some(Hit::Close), |slot| slot.bg(press));
        let label = self.i18n.tr("preview.close");
        let slot = accessible_control(
            slot,
            Some(Hit::Close),
            label.clone(),
            focused,
            None,
            self,
            cx,
        );
        let slot = crate::controls::tooltip(slot, "ql-expanded-close", label)
            .child(mark(Glyph::Close, icon, look.foreground))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ql, _, _, cx| {
                    ql.chrome_armed = ql.chrome_visible(Hit::Close);
                    if !ql.chrome_armed {
                        return;
                    }
                    ql.pressed = Some(Hit::Close);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(click(Hit::Close)));
        super::observations::close_slot(slot, &self.observations).into_any_element()
    }

    /// Treats empty ground surrounding a non-full-bleed expanded image as outside the card so clicking it closes Quick Look.
    pub(super) fn expanded_image_hit_inside(
        &self,
        inside: bool,
        at: Point<Pixels>,
        card: Bounds<Pixels>,
    ) -> bool {
        if self
            .observations
            .borrow()
            .info
            .is_some_and(|rect| rect.contains(&at))
        {
            return true;
        }
        if !inside || !self.expanded || self.zoom > 1. {
            return inside;
        }
        let Some(subject) = self.subject.as_ref() else {
            return inside;
        };
        if !matches!(subject.body, Body::Image { .. } | Body::Raw { .. }) {
            return inside;
        }
        if self.svg.as_ref().is_some_and(|svg| svg.refusal.is_some()) {
            return inside;
        }
        if self
            .observations
            .borrow()
            .close
            .is_some_and(|rect| rect.contains(&at))
        {
            return true;
        }
        let inset = self.picture_inset() as f32;
        if self.picture_has_bar(&subject.body)
            && at.y < card.origin.y + px(inset + look::bar_height(self.scale))
        {
            return true;
        }
        if matches!(subject.body, Body::Raw { .. })
            && at.y >= card.bottom() - px(inset + look::bar_height(self.scale))
        {
            return true;
        }
        let (w, h) = (
            f64::from(f32::from(card.size.width)),
            f64::from(f32::from(card.size.height)),
        );
        let Some((_, fit, source)) = self.picture_fit(w, h) else {
            return inside;
        };
        let (pw, ph) = self.picture_size(&fit, source);
        let picture = Bounds::new(
            card.origin + point(px(inset + fit.x as f32), px(inset + fit.y as f32)),
            size(px(pw as f32), px(ph as f32)),
        );
        picture.contains(&at)
    }
}
