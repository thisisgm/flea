//! A read-only metadata card, driven by the subject that is actually on screen.
use super::{look, Body, Look, QuickLook, Subject};
use crate::g2::media_preview::ink::size::STRIP as MEDIA_STRIP_HEIGHT;
use crate::palette::{color, role};
use flea::theme::ensure_ratio;
use flea::ui_logic_preview_core::quick_info::{self, Info};
use gpui::{div, prelude::*, px, App, Bounds, Hsla, IntoElement, Pixels, Role, Size};

#[derive(Default)]
pub(super) struct Overlay {
    pub(super) shown: bool,
    pending: bool,
    pub(super) facts: Option<Info>,
}

impl QuickLook {
    pub(crate) fn defer_info(&mut self, pending: bool, cx: &mut gpui::Context<Self>) {
        if self.info.pending != pending {
            self.info.pending = pending;
            if self.info.shown {
                cx.notify();
            }
        }
    }

    pub(crate) fn set_info_facts(&mut self, facts: Option<Info>) {
        self.info.facts = facts;
        self.info.pending = false;
    }

    pub(super) fn info_card(
        &self,
        subject: &Subject,
        body: &Body,
        card: Bounds<Pixels>,
        viewport: Size<Pixels>,
        look: &Look,
        cx: &App,
    ) -> Option<impl IntoElement> {
        let info = self
            .info
            .facts
            .as_ref()
            .filter(|_| self.info.shown && !self.info.pending)?;
        let facts = info.facts(&self.i18n, self.info_detail(subject, cx));
        let scale = self.scale;
        let inset = scale.px(10.);
        let pad = scale.px(9.);
        let line = scale.px(19.);
        let bar = px(look::bar_height(scale));
        let local_top = if self.expanded_image_has_close(Some(body)) {
            self.expanded_close_size() + inset * 2.
        } else if self.body_has_bar(body) {
            bar + inset
        } else {
            inset
        };
        let width = scale
            .px(280.)
            .min((viewport.width - inset * 2.).max(px(1.)));
        let height = line * (facts.len() + 1) as f32 + pad * 2. + px(2.);
        let card_room = card.size.width - inset * 2.;
        // The compact width keeps both insets on a minimum-width name-bar card at text 14.
        let compact_width = width.min(card_room.max(scale.px(260.)));
        let max_top = (viewport.height - inset - height).max(inset);
        let below = (card.bottom() + inset).min(max_top);
        let above = card.top() - inset - height;
        let fits_width = compact_width <= card_room;
        let bottom_chrome = match body.doc().map(|doc| &doc.view) {
            Some(super::doc::View::Media(_)) => bar.max(px(MEDIA_STRIP_HEIGHT)),
            _ => bar,
        };
        let room = card.size.height - local_top - height - bottom_chrome;
        let fits_height = room >= px(0.);
        let fits_below = below >= card.bottom();
        let fits_above = above >= self.band + inset;
        let centered_trailing = (viewport.width - card.center().x - width * 0.5)
            .min(viewport.width - width - inset)
            .max(inset);
        // If the outside gaps are too short, keep the full width but use the inset's chrome clearance.
        let (width, trailing, top, extra_height) =
            if fits_height && (fits_width || (!fits_below && !fits_above)) {
                let clearance = self.text_row_clearance(body, local_top + height, bar, cx);
                let (width, trailing) = if fits_width {
                    (compact_width, viewport.width - card.right() + inset)
                } else {
                    (width, centered_trailing)
                };
                (width, trailing, card.top() + local_top, clearance.min(room))
            } else {
                let top = if fits_below || !fits_above {
                    below
                } else {
                    above
                };
                (width, centered_trailing, top, px(0.))
            };

        let name = crate::row::shown_name(&subject.name);
        let name = crate::row::filename::strip_bidi_controls(&name).replace(char::is_control, " ");
        let summary = facts
            .iter()
            .map(|fact| format!("{}: {}", fact.label, fact.value))
            .collect::<Vec<_>>()
            .join(". ");
        let [ground, border, ink, muted] = panel_inks(look);
        let word = |value: String| {
            div()
                .line_height(line)
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(value)
        };
        let title = div()
            .line_height(line)
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis_middle()
            .font_weight(gpui::FontWeight::SEMIBOLD);
        Some(
            div()
                .id("pv1-info")
                .debug_selector(|| "pv1-info".into())
                .role(Role::Group)
                .aria_label(self.i18n.tr("keys.action.quickLookInfo"))
                .aria_description(format!("{name}. {summary}"))
                .absolute()
                .top(top)
                .right(trailing)
                .w(width)
                .p(pad)
                .py(pad + extra_height * 0.5)
                .rounded(look.control_corner)
                .border_1()
                .border_color(border)
                .bg(ground)
                .overflow_hidden()
                .text_size(gpui::px(scale.caption))
                .text_color(ink)
                .child(super::observations::bounds(
                    &self.observations,
                    |observed, bounds| {
                        observed.info = Some(bounds);
                    },
                ))
                .child(crate::row::filename::caption(title, name))
                .children(facts.into_iter().map(|fact| {
                    div()
                        .flex()
                        .justify_between()
                        .gap(scale.px(7.))
                        .child(word(fact.label).text_color(muted))
                        .child(word(fact.value).flex_shrink_0().max_w(gpui::relative(0.7)))
                })),
        )
    }

    // The panel ends between lines in a resting code or plain text preview.
    fn text_row_clearance(&self, body: &Body, bottom: Pixels, bar: Pixels, cx: &App) -> Pixels {
        let Some(super::doc::View::Code(code)) = body.doc().map(|doc| &doc.view) else {
            return px(0.);
        };
        let code = code.read(cx);
        if code.lines.total == 0 {
            return px(0.);
        }
        let metrics = code.metrics;
        let border = if self.expanded {
            0.
        } else {
            super::geometry::BORDER as f32
        };
        let text_top = f32::from(bar) + border + metrics.top;
        px((text_top - f32::from(bottom)).rem_euclid(metrics.row.max(1.)))
    }

    fn info_detail(&self, subject: &Subject, cx: &App) -> Option<(&'static str, String)> {
        match &subject.body {
            Body::Image { w, h, .. } | Body::Link { w, h, .. } | Body::Raw { w, h, .. }
                if !flea::ui_logic_preview_core::pixels::is_dxf_name(&subject.name) =>
            {
                quick_info::pixels(&self.i18n, *w as i64, *h as i64)
            }
            Body::Doc(doc) => {
                if let super::doc::View::Media(media) = &doc.view {
                    let player = media.player.read(cx);
                    let pixels = player.source_size.and_then(|(w, h)| {
                        quick_info::pixels(&self.i18n, i64::from(w), i64::from(h))
                    });
                    let duration = if player.duration > 0 {
                        player.duration
                    } else {
                        media.known.probe_duration_ms
                    };
                    return pixels.or_else(|| {
                        (duration > 0).then(|| quick_info::duration(&self.i18n, duration))
                    });
                }
                let pages = doc.pages(cx)?;
                let pdf = pages.read(cx);
                page_fact(&self.i18n, pdf.surface.page_count(), pdf.first)
            }
            _ => None,
        }
    }
}

fn page_fact(
    i18n: &flea::i18n::I18n,
    count: usize,
    first: Option<usize>,
) -> Option<(&'static str, String)> {
    (count > 0).then(|| {
        let plus = if flea::ui_logic_doc_preview::viewer::cut(count, first) {
            "+"
        } else {
            ""
        };
        (
            "preview.fact.pages",
            format!("{}{plus}", i18n.locale().format_count(count as i64)),
        )
    })
}

fn panel_inks(look: &Look) -> [Hsla; 4] {
    let surface = color(look.surface).alpha(1.);
    let foreground = color(look.foreground).alpha(1.);
    let ground = surface.mix(foreground, 0.08).quantized();
    let on_panel = |ink, floor| {
        role(ensure_ratio(
            color(ink).alpha(1.).quantized(),
            ground,
            floor,
        ))
    };
    [
        role(ground),
        on_panel(look.controls.bezel, 3.55),
        on_panel(look.foreground, 7.),
        on_panel(look.controls.muted, 5.55),
    ]
}

#[cfg(test)]
#[path = "info_tests.rs"]
mod tests;
