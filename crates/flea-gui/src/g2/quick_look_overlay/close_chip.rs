//! Exit controls for expanded images: a top-right close button and empty-ground hit testing.
use super::{
    bar::{accessible_control, click},
    glyph::Glyph,
    look::{self, Look},
    Body, Hit, QuickLook,
};
use gpui::{
    canvas, div, point, prelude::*, px, size, AnyElement, BorderStyle, Bounds, Context,
    HitboxBehavior, MouseButton, Pixels, Point,
};

impl QuickLook {
    /// True when an expanded barless image or RAW card shows its floating close chip.
    pub(super) fn expanded_image_has_close(&self, body: Option<&Body>) -> bool {
        self.expanded
            && self.chrome_visible(Hit::Close)
            && body.is_some_and(|b| {
                matches!(b, Body::Image { .. } | Body::Raw { .. }) && !self.picture_has_bar(b)
            })
            && self.svg.as_ref().is_none_or(|svg| svg.refusal.is_none())
    }

    /// True when `shown` renders the floating close chip on the active surface.
    pub(super) fn surface_has_floating_close(&self, shown: &Body) -> bool {
        self.expanded
            && matches!(shown, Body::Image { .. } | Body::Raw { .. })
            && !self.picture_has_bar(shown)
    }

    /// True when the active surface visibly mounts the floating close chip right now.
    pub(super) fn floating_close_shown(&self, cx: &gpui::App) -> bool {
        let show_subject = self.kept_shown || (self.revealed && self.content_ready(cx));
        let refusal = self.svg.as_ref().and_then(|s| s.refusal);
        show_subject
            && !self.waiting_drawn(cx)
            && self.expanded
            && self.subject.as_ref().is_some_and(|subject| {
                let shown = self.shown_body(subject, refusal, cx);
                self.surface_has_floating_close(shown.as_ref())
            })
    }

    /// Clears stale close-chip hover state when the floating close chip is unmounted.
    pub(super) fn clear_close_chip_hover(&mut self) {
        if self.hovered == Some(Hit::Close) {
            self.hovered = None;
            self.observations.borrow_mut().close_hovered = false;
            self.close_chip_generation = self.close_chip_generation.wrapping_add(1);
        }
    }

    pub(super) fn expanded_close_size(&self) -> Pixels {
        px(look::bar_height(self.scale) - 2.).max(px(crate::controls::HIT_MIN))
    }

    /// Floating top-right close button shown on expanded barless images so full-bleed photos always have a visible exit.
    pub(super) fn expanded_image_close(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let focused = self.focused == Some(Hit::Close);
        let active_focus = focused && look.window_active;
        let pressed = self.pressed == Some(Hit::Close);
        let side = self.expanded_close_size();
        let inset = self.scale.px(10.);
        let icon = self.scale.of(look::CHROME_MARK);
        let corner = px(crate::controls::control_radius(
            f32::from(look.control_corner),
            crate::controls::Radius::Standard,
        ));
        let controls = look.controls;
        let foreground = look.foreground;
        let muted_frame = look.muted_frame;
        let observations = self.observations.clone();
        let generation = self.close_chip_generation;
        let slot = div()
            .id(("pv1-close", generation as usize))
            .debug_selector(|| "pv1-close".into())
            .absolute()
            .top(inset)
            .right(inset)
            .size(side);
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
        crate::controls::tooltip(slot, label)
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, cx| {
                        observations.borrow_mut().close = Some(bounds);
                        // Resolve hover synchronously from the current frame's live hitbox so Frame 1 after a cached swap or double expand toggle paints the hovered pair without waiting on deferred on_hover, while keeping keyboard modality independent and modal occlusion intact.
                        let live_hovered = !cx.has_active_drag()
                            && (hitbox.is_hovered(window)
                                || (window.last_input_was_keyboard()
                                    && hitbox.should_handle_scroll(window)));
                        let paint = crate::controls::button_paint(
                            controls,
                            flea::ui_logic_file_ops::card::ButtonState {
                                focused: active_focus,
                                hovered: live_hovered,
                                pressed,
                                ..Default::default()
                            },
                        );
                        let ground = if !active_focus && !live_hovered && !pressed {
                            paint.ground.opacity(0.92)
                        } else {
                            paint.ground
                        };
                        let mark_ink = if active_focus || live_hovered || pressed {
                            paint.label
                        } else {
                            foreground
                        };
                        let (border_width, border_color) = if active_focus {
                            (px(0.), gpui::transparent_black())
                        } else {
                            (px(1.), muted_frame)
                        };
                        window.paint_quad(gpui::quad(
                            bounds,
                            corner,
                            ground,
                            border_width,
                            border_color,
                            BorderStyle::Solid,
                        ));
                        let icon_size = px(icon);
                        let icon_bounds = Bounds::new(
                            bounds.origin
                                + point(
                                    (bounds.size.width - icon_size) / 2.,
                                    (bounds.size.height - icon_size) / 2.,
                                ),
                            size(icon_size, icon_size),
                        );
                        Glyph::Close.paint(icon_bounds, mark_ink, window, cx);
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |ql, hovered: &bool, _, cx| {
                if ql.close_chip_generation != generation
                    || !ql.is_open()
                    || !ql.floating_close_shown(cx)
                {
                    if ql.close_chip_generation == generation && ql.hovered == Some(Hit::Close) {
                        ql.clear_close_chip_hover();
                        cx.notify();
                    } else if !ql.is_open() {
                        ql.observations.borrow_mut().close_hovered = false;
                    }
                    return;
                }
                ql.observations.borrow_mut().close_hovered = *hovered;
                let next = if *hovered {
                    Some(Hit::Close)
                } else if ql.hovered == Some(Hit::Close) {
                    None
                } else {
                    ql.hovered
                };
                if ql.hovered != next {
                    ql.hovered = next;
                    cx.notify();
                }
            }))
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
            .on_click(cx.listener(click(Hit::Close)))
            .into_any_element()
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
