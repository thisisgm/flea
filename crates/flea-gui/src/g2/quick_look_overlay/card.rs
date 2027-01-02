//! The Quick Look card: the ground, then each kind's surface as its board draws it.
use super::{
    bar::{self, Name},
    glyph::Glyph,
    look::{self, Look},
    shield::{OnPointer, Shield},
    viewport::pane,
    waiting::recipe,
    Body, QuickLook,
};
use crate::row::marks::Mark;
use flea::ui_logic_preview_core::scroll;
use gpui::{
    div, prelude::*, px, AnyElement, Bounds, Context, Hsla, Pixels, Render, SharedString, Window,
};
use std::rc::Rc;

#[path = "card_diff.rs"]
mod diff;
use diff::diff_row;

#[cfg(test)]
#[path = "s5_motion_tests.rs"]
mod s5_tests;

impl Render for QuickLook {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.window = Some(window.window_handle());
        self.device_scale = f64::from(window.scale_factor());
        self.band = crate::window::title_band::band(window, cx);
        self.forget_painted_bounds();
        self.drop_retired(window);
        if !self.visible() {
            self.clear_close_chip_hover();
            return div().into_any_element();
        }
        let scale =
            crate::g2::type_scale::TypeScale::at(&crate::list::Typeface::for_window(window, cx));
        if self.scale != scale {
            self.diff_widths = Default::default();
            self.scale = scale;
        }
        let picture = self
            .subject
            .as_ref()
            .is_some_and(|s| s.body.picture_path().is_some());
        self.plugin_bar_min = self.measure_plugin_bar(window);
        // Start raster work before making the card visible.
        if picture && !self.svg_refused() {
            let card = self.card(window.viewport_size());
            self.picture_raster(
                f64::from(f32::from(card.size.width)),
                f64::from(f32::from(card.size.height)),
                window,
                cx,
            );
        }
        let ready = self.content_ready(cx);
        if ready && !self.revealed && self.has_doc() && !self.holds_waiting(cx) {
            self.doc_changed(cx);
        }
        let waiting = self.waiting_drawn(cx);
        if waiting {
            self.waiting_painted(cx);
            // An answer already in owes the frame that ends the card's minimum, whichever path brought it.
            if !self.waiting(cx) {
                self.holds_waiting(cx);
            }
        }
        let holding = self.held.is_some() && !self.revealed && !waiting;
        let show_subject = self.kept_shown || self.revealed && ready;
        let motion = self.motion.sample(
            holding || show_subject || waiting,
            window.frame_time(),
            cx.reduce_motion(),
        );
        self.observe_frames(window, cx);
        let look = self.window_look(window, cx);
        let card = self.card(window.viewport_size());
        match self.viewport(card, window) {
            Some(view) => self.scroll.fit(view),
            None => self.scroll.view = None,
        }
        let this = cx.entity().downgrade();
        let on_pointer: OnPointer = Rc::new(move |hand, window, cx| {
            let viewport = window.viewport_size();
            let _ = this.update(cx, |ql, cx| ql.pointer(hand, viewport, cx));
        });
        // Unrevealed, the ground still takes every event but draws nothing, so the held listing shows through.
        let ground = look.scrim().opacity(motion.opacity);
        let mut overlay = div().absolute().size_full().child(
            Shield::new(card, self.band, ground, on_pointer)
                .dragging(self.scroll.drag.is_some() || self.scroll.pan.is_some()),
        );
        let visible_surface = show_subject && !waiting;
        if !visible_surface {
            self.clear_close_chip_hover();
        }
        // A mounted view lays out unseen while held back, so it can ask for its first screen before the reveal.
        if show_subject || self.has_doc() {
            let (surface, floating_close) =
                self.render_surface(card, None, visible_surface, &look, window, cx);
            if visible_surface && !floating_close {
                self.clear_close_chip_hover();
            }
            overlay = overlay.child(
                div()
                    .absolute()
                    .size_full()
                    .when(!visible_surface, |layer| layer.invisible())
                    .child(surface),
            );
        }
        if holding {
            overlay = overlay.children(self.held_layer(&look, window, cx));
        }
        if waiting {
            overlay = overlay.children(self.waiting_card(card, &look, cx));
        }
        let landed = self.observations.borrow().landed();
        if self.revealed && self.content_landed(cx) && !landed {
            self.observe_reveal(false, cx);
        }
        let trace = self.trace.clone();
        if let Some(trace) = &trace {
            trace.observe(window, cx);
        }
        let full = trace.is_some() && self.full_quality(cx);
        let frames = self.observation_frames.clone();
        let stamp = super::observed_frames::Stamp {
            visible: motion.visible,
            ready: ready || self.kept_shown,
            holding,
            loading: waiting,
        };
        overlay = overlay.child(
            gpui::canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    if let Some(trace) = &trace {
                        trace.stage(window, stamp.visible && stamp.ready && !stamp.holding, full);
                    }
                    if let Some(id) = window.current_draw_id() {
                        frames.borrow_mut().stage(id, stamp);
                    }
                },
            )
            .absolute()
            .size_full(),
        );
        overlay.into_any_element()
    }
}

pub(super) fn text(content: &str, size: f32, ink: Hsla) -> gpui::Div {
    div()
        .text_size(px(size))
        .text_color(ink)
        .whitespace_nowrap()
        .child(SharedString::from(content.to_owned()))
}

impl QuickLook {
    /// A held card passes its last raster, so drawing it asks for no new decode.
    pub(super) fn surface(
        &mut self,
        card: Bounds<Pixels>,
        raster: Option<super::RasterState>,
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_surface(card, raster, false, look, window, cx).0
    }

    fn render_surface(
        &mut self,
        card: Bounds<Pixels>,
        raster: Option<super::RasterState>,
        visible_close: bool,
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, bool) {
        let s = self.scale;
        let (w, h) = (
            f64::from(f32::from(card.size.width)),
            f64::from(f32::from(card.size.height)),
        );
        let is_held = raster.is_some();
        let id = if is_held { "pv1-card-held" } else { "pv1-card" };
        let raster = raster.unwrap_or_else(|| {
            self.svg
                .as_ref()
                .map(super::SvgPicture::state)
                .unwrap_or_default()
        });
        let frame = if self.held.is_none() {
            self.picture_frame(&raster, w, h, cx)
        } else {
            0
        };
        let subject = self.subject.as_ref().expect("an open card has a subject");
        // A refused or unreadable host-decoded picture shows the kind's can't-show card, never img(path).
        let shown = self.shown_body(subject, raster.refusal, cx);
        let floating_close =
            visible_close && !is_held && self.surface_has_floating_close(shown.as_ref());
        let framed = shown.framed(cx)
            || ((self.name_bar.is_shown() || self.plugin_pager().is_some())
                && shown.picture_path().is_some());
        let look = &look.on_ground(framed, window, cx);
        let mut surface = crate::accessibility::dialog(
            div().id(id).debug_selector(move || id.into()),
            self.i18n.tr("keys.preview"),
            crate::row::shown_name(&subject.name).as_ref(),
        )
        .absolute()
        .left(card.origin.x)
        .top(card.origin.y)
        .w(card.size.width)
        .h(card.size.height)
        .flex()
        .flex_col()
        .overflow_hidden()
        .children(self.painted_bounds(|observed, bounds| observed.surface = Some(bounds)));
        surface = if framed {
            let surface = surface.bg(look.surface);
            if self.expanded {
                surface
            } else {
                surface
                    .border_1()
                    .border_color(look.muted_frame)
                    .rounded(look.corner)
            }
        } else {
            surface.bg(crate::window::glass::ground(look.background, window, cx))
        };
        surface = surface.children(crate::g2::doc_preview::html::capture::frame(
            subject.body.doc().and_then(|doc| match &doc.view {
                super::doc::View::Html(view) => Some(view.clone()),
                _ => None,
            }),
            1.,
            look.muted_frame,
            look.surface,
        ));
        let mark_of = subject.mark_with_languages(self.languages);
        let children: Vec<AnyElement> = match shown.as_ref() {
            Body::Text { lines, count } => {
                let name = Name {
                    text: &subject.name,
                    hidden: subject.hidden,
                    tail: Some((count, look.muted)),
                };
                let mut parts = vec![bar::bar(mark_of, name, None, false, look, self, cx)];
                if let Some(view) = self.scroll.view {
                    let y = self.scroll.y;
                    let (first, last) = scroll::rows_in_view(
                        y,
                        0.,
                        f64::from(s.of(look::TEXT_LINE)),
                        f64::from(f32::from(view.bounds.size.height)),
                        lines.len(),
                    );
                    let rows = (first..last).map(|i| {
                        div()
                            .debug_selector(move || format!("pv1-line-{i}"))
                            .absolute()
                            .left(px(s.of(look::TEXT_LEFT) - s.of(look::PAD)))
                            .right(px(s.of(look::TEXT_RIGHT) - s.of(look::PAD)))
                            .top(px((i as f64 * f64::from(s.of(look::TEXT_LINE)) - y) as f32))
                            .h(s.px(look::TEXT_LINE))
                            .line_height(s.px(look::TEXT_LINE))
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(text(&lines[i], s.body, look.foreground))
                            .into_any_element()
                    });
                    let pane = pane(
                        look::bar_height(s) + s.of(look::PAD),
                        s.of(look::PAD),
                        s.of(look::TEXT_VIEW_BOTTOM),
                    )
                    .children(
                        self.painted_bounds(|observed, bounds| observed.surface = Some(bounds)),
                    )
                    .children(rows)
                    .children(self.scroll.bars(look));
                    // File content keeps its own layout in a mirrored window.
                    parts.push(crate::locale_geometry::unmirrored(pane).into_any_element());
                }
                parts
            }
            Body::Image { .. } | Body::Link { .. } | Body::Raw { .. } => {
                let mut parts = self.picture_parts(subject, w, h, &raster, frame, look, cx);
                if floating_close {
                    parts.push(self.expanded_image_close(look, cx));
                }
                parts
            }
            Body::CannotShow {
                sentence, error, ..
            } => {
                let mut parts = Vec::new();
                let (glyph, mark_ink, ink, top) = if *error {
                    let name = Name {
                        text: &subject.name,
                        hidden: subject.hidden,
                        tail: None,
                    };
                    parts.push(bar::bar(mark_of, name, None, true, look, self, cx));
                    (
                        Glyph::Alert,
                        look.error,
                        look.foreground,
                        look::bar_height(s),
                    )
                } else {
                    (Glyph::Row(Mark::File), look.meta, look.meta, 0.)
                };
                let button = super::button::open_with(self, look, is_held, window, cx);
                parts.push(recipe(s, glyph, mark_ink, sentence, ink, Some(button), top));
                parts
            }
            Body::Diff { title, copy, rows } => {
                let name = Name {
                    text: title,
                    hidden: subject.hidden,
                    tail: None,
                };
                let edge = if self.expanded { 0. } else { -1. };
                let head = bar::bar(mark_of, name, Some(copy), false, look, self, cx);
                let mut parts = vec![div()
                    .absolute()
                    .left(px(edge))
                    .top(px(edge))
                    .right(px(edge))
                    .child(head)
                    .into_any_element()];
                if let Some(view) = self.scroll.view {
                    let (y, x) = (self.scroll.y, self.scroll.x);
                    let visible = view.diff_rows(y, rows.len(), s);
                    let width = view
                        .content_w
                        .max(f64::from(f32::from(view.bounds.size.width)));
                    let lines = visible.map(|i| diff_row(i, &rows[i], s, look, (x, y), width));
                    let pane = pane(look::bar_height(s) + edge, 0., 0.)
                        .children(lines)
                        .children(self.scroll.bars(look));
                    // File content keeps its own layout in a mirrored window.
                    parts.push(crate::locale_geometry::unmirrored(pane).into_any_element());
                }
                parts
            }
            Body::Pending => Vec::new(),
            Body::Doc(doc) => self.doc_parts(subject, doc, card, look, is_held, window, cx),
            // A Compare whose diff is still out draws its bar alone, and the waiting mark after the hold.
            Body::Refused { title, sentence } if sentence.is_empty() => {
                vec![bar::refusal_bar(mark_of, title, look, self, cx)]
            }
            Body::Refused { title, sentence } => vec![
                bar::refusal_bar(mark_of, title, look, self, cx),
                recipe(
                    s,
                    Glyph::Row(Mark::File),
                    look.meta,
                    sentence,
                    look.meta,
                    None,
                    look::bar_height(s),
                ),
            ],
        };
        let surface = surface
            .children(children)
            .children((!is_held).then(|| self.plugin_turn_notice(look)).flatten());
        if let Some(info) = (!is_held)
            .then(|| self.info_card(subject, &shown, card, window.viewport_size(), look, cx))
            .flatten()
        {
            return (
                div()
                    .absolute()
                    .size_full()
                    .child(surface)
                    .child(info)
                    .into_any_element(),
                floating_close,
            );
        }
        (surface.into_any_element(), floating_close)
    }
}
