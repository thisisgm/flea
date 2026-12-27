//! A read-only metadata card, driven by the subject that is actually on screen.
use super::{look, Body, Look, QuickLook, Subject};
use flea::ui_logic_preview_core::quick_info::{self, Info};
use gpui::{div, prelude::*, App, Bounds, IntoElement, Pixels, Role};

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
        bounds: Bounds<Pixels>,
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
        let top = if self.body_has_bar(body) || self.expanded_image_has_close(Some(body)) {
            gpui::px(look::bar_height(scale)) + inset
        } else {
            inset
        };
        let width = scale.px(280.).min(bounds.size.width - inset - inset);
        let height = line * (facts.len() + 1) as f32 + pad * 2. + gpui::px(2.);
        // The lower bar may appear on pointer contact or when a picture is zoomed.
        if width < scale.px(120.)
            || top + height + gpui::px(look::bar_height(scale)) > bounds.size.height
        {
            return None;
        }

        let name = crate::row::shown_name(&subject.name).replace(char::is_control, " ");
        let summary = facts
            .iter()
            .map(|fact| format!("{}: {}", fact.label, fact.value))
            .collect::<Vec<_>>()
            .join(". ");
        let mut ground = look.surface;
        ground.a = 1.;
        let ink = crate::palette::controls::contrast_ink(ground);
        let word = |value: String| {
            div()
                .line_height(line)
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(value)
        };
        Some(
            div()
                .id("pv1-info")
                .debug_selector(|| "pv1-info".into())
                .role(Role::Group)
                .aria_label(self.i18n.tr("keys.action.quickLookInfo"))
                .aria_description(format!("{name}. {summary}"))
                .absolute()
                .top(top)
                .right(inset)
                .w(width)
                .p(pad)
                .rounded(look.control_corner)
                .border_1()
                .border_color(ink.opacity(0.26))
                .bg(ground)
                .overflow_hidden()
                .text_size(gpui::px(scale.caption))
                .text_color(ink)
                .child(word(name).font_weight(gpui::FontWeight::SEMIBOLD))
                .children(facts.into_iter().map(|fact| {
                    div()
                        .flex()
                        .justify_between()
                        .gap(scale.px(7.))
                        .child(word(fact.label))
                        .child(word(fact.value).flex_shrink_0().max_w(gpui::relative(0.7)))
                })),
        )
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
                let pages = doc.pages(cx)?.read(cx).surface.page_count();
                (pages > 0).then(|| {
                    (
                        "preview.fact.pages",
                        self.i18n.locale().format_count(pages as i64),
                    )
                })
            }
            _ => None,
        }
    }
}
