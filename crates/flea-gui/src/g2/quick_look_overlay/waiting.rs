//! LoadingState.qml for every card kind: nothing for `delay::SHOW_AFTER_MS`, then the kind's mark over "reading" until the first answer lands.
use super::{
    bar::mark,
    card::text,
    look::{self, Look},
    Body, QuickLook,
};
use crate::feedback::delay;
use gpui::{div, prelude::*, px, AnyElement, App, Context};

impl QuickLook {
    /// A new subject starts its hold; the mark may draw once `delay::SHOW_AFTER_MS` passes with the answer still out.
    pub(super) fn arm_waiting(&mut self, cx: &mut Context<Self>) {
        self.waiting_due = false;
        self.waiting_hold = Some(delay::wake(delay::SHOW_AFTER_MS, cx, |look, cx| {
            look.waiting_hold = None;
            // Only an answer still out when the hold ends draws the mark; one that landed inside it ended the wait.
            look.waiting_due = look.waiting(cx);
            if look.waiting_due {
                cx.notify();
            }
        }));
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
            Body::Text { lines, count } => lines.is_empty() && count.is_empty(),
            // A sizeless meta reply mounts CannotShow, so an unsized picture still waits on meta or its header.
            Body::Image { w, .. } | Body::Link { w, .. } | Body::Raw { w, .. } => *w <= 0.,
            Body::Doc(doc) => !doc.ready(cx),
            Body::Refused { sentence, .. } => sentence.is_empty(),
            Body::CannotShow { .. } | Body::Diff { .. } => false,
        }
    }

    /// The waiting mark over the card, once its hold has run out with the answer still out.
    pub(super) fn waiting_mark(&self, look: &Look, cx: &App) -> Option<AnyElement> {
        if !self.waiting_due || !self.waiting(cx) {
            return None;
        }
        let subject = self.subject.as_ref()?;
        Some(
            div()
                .debug_selector(|| "pv1-waiting".into())
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(look::GAP))
                .child(mark(
                    subject.mark_with_languages(self.languages),
                    look::MARK,
                    look.muted,
                ))
                .child(text(
                    &self.i18n.tr("pane.reading"),
                    look::CAPTION,
                    look.muted,
                ))
                .into_any_element(),
        )
    }
}
