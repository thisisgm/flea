//! The waiting card replaces held content once the shared loading delay passes.
use super::{
    bar::{mark, refusal_bar},
    card::text,
    glyph::Glyph,
    look::{self, Look},
    Body, QuickLook,
};
use crate::feedback::delay;
use gpui::{div, prelude::*, px, AnyElement, App, Bounds, Context, Hsla, Pixels};

impl QuickLook {
    /// A new subject starts its hold; the mark may draw once `delay::SHOW_AFTER_MS` passes with the answer still out.
    pub(super) fn arm_waiting(&mut self, cx: &mut Context<Self>) {
        self.waiting_due = false;
        self.waiting_hold = Some(delay::wake(delay::SHOW_AFTER_MS, cx, |look, cx| {
            look.waiting_hold = None;
            look.reveal_waiting(cx);
        }));
    }

    pub(crate) fn reveal_waiting(&mut self, cx: &mut Context<Self>) {
        if self.waiting(cx) {
            self.waiting_due = true;
            self.observe_reveal(true, cx);
            self.release_held(cx);
            cx.notify();
        }
    }

    /// End the first wait so later scrolls within the mounted document cannot show its loading mark.
    pub(super) fn end_waiting(&mut self) {
        self.waiting_due = false;
        self.waiting_hold = None;
    }

    /// A step inside the subject that takes its answer back, a sheet turn or a word, holds the mark as a new subject does.
    pub(super) fn rearm_waiting(&mut self, waiting: bool, cx: &mut Context<Self>) {
        if !waiting && self.waiting(cx) {
            self.arm_waiting(cx);
        }
    }

    /// The subject has nothing of its answer yet: no lines, no picture size, no first screen, no Compare reply.
    pub fn waiting(&self, cx: &App) -> bool {
        let Some(subject) = self.subject.as_ref() else {
            return false;
        };
        match &subject.body {
            Body::Pending => true,
            Body::Text { lines, count } => lines.is_empty() && count.is_empty(),
            Body::Image { .. } | Body::Link { .. } | Body::Raw { .. } => !self.content_ready(cx),
            Body::Doc(doc) => !doc.ready(cx),
            Body::Refused { sentence, .. } => sentence.is_empty(),
            Body::CannotShow { .. } | Body::Diff { .. } => false,
        }
    }

    /// The incoming subject gets its own ground once the wait is due.
    pub(super) fn waiting_card(
        &self,
        card: Bounds<Pixels>,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let subject = self.subject.as_ref()?;
        Some(
            div()
                .debug_selector(|| "pv1-waiting".into())
                .absolute()
                .left(card.origin.x)
                .top(card.origin.y)
                .w(card.size.width)
                .h(card.size.height)
                .bg(look.surface)
                .rounded(look.corner)
                .border_1()
                .border_color(look.muted_frame)
                .flex()
                .flex_col()
                .child(refusal_bar(
                    subject.mark_with_languages(self.languages),
                    &subject.name,
                    look,
                    self,
                    cx,
                ))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(self.scale.px(look::GAP))
                        .child(mark(
                            subject.mark_with_languages(self.languages),
                            self.scale.of(look::MARK),
                            look.muted,
                        ))
                        .child(text(
                            &self.i18n.tr("pane.reading"),
                            self.scale.caption,
                            look.muted,
                        )),
                )
                .into_any_element(),
        )
    }
}

/// The can't-show recipe: the 40 px mark, the 14 px sentence 9 px under it, and the button 9 px more down.
pub(super) fn recipe(
    s: crate::g2::type_scale::TypeScale,
    glyph: Glyph,
    mark_ink: Hsla,
    sentence: &str,
    ink: Hsla,
    button: Option<AnyElement>,
    top: f32,
) -> AnyElement {
    div()
        .id("pv1-recipe")
        .debug_selector(|| "pv1-recipe".into())
        .absolute()
        .left_0()
        .right_0()
        .top(px(top))
        .bottom_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .line_height(gpui::relative(1.2))
        .gap(s.px(look::GAP))
        .child(mark(glyph, s.of(look::MARK), mark_ink))
        .child(text(sentence, s.body, ink))
        .children(button)
        .into_any_element()
}
