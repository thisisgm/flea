//! The pending column keeps its frame and facts while the shared Omi marks its wait, once the wait has lasted the delay.
use super::*;
use gpui::{div, prelude::*, px};

impl SelectionPreview {
    /// A wait starts with its pending subject; the mark and caption may draw once it has lasted `delay::SHOW_AFTER_MS`.
    pub(super) fn reveal(&mut self, cx: &mut Context<Self>) -> bool {
        let now = self.now(cx);
        let waiting = self.visible
            && self.refinement_mode != super::owner::RefinementMode::Empty
            && (self.pending.is_some()
                || self.drawn.is_none()
                || self.refinement_mode == super::owner::RefinementMode::Navigating);
        let mut swap = self.port.0.borrow_mut();
        let due = swap.wait.observe(waiting, now);
        let later = swap.wait.held_until(now);
        drop(swap);
        // poll() folds the same time into its cap and minimum timer; a wait with no pending subject arms it here.
        if self.timer.is_none() && later.is_some() {
            self.arm(later, cx);
        }
        due
    }

    pub(crate) fn loading(&self) -> bool {
        self.pending.is_some() && (!self.port.0.borrow().holding || self.drawn.is_none())
    }

    /// The pending row after the hold expires, otherwise the retained frame.
    pub(crate) fn presented(&self) -> Option<&Frame> {
        if self.loading() {
            self.pending.as_ref()
        } else {
            self.drawn.as_ref()
        }
    }

    pub(crate) fn loading_frame(&self, frame: &Frame) -> bool {
        self.loading()
            && self
                .pending
                .as_ref()
                .is_some_and(|pending| pending.generation == frame.generation)
    }

    pub(super) fn loading_view(&self, ink: gpui::Hsla) -> gpui::Div {
        *self.play_rect.borrow_mut() = None;
        // render() shows the mark only once the wait is due; until then the waiting area draws nothing.
        if !self.loading_mark.shown() {
            return div().size_full();
        }
        let port = self.port.clone();
        let epoch = self.epoch;
        let loading_mark = gpui::canvas(
            |_, _, _| (),
            move |_, _, _, cx| {
                let now = cx
                    .background_executor()
                    .now()
                    .saturating_duration_since(epoch)
                    .as_millis() as u64;
                let mut swap = port.0.borrow_mut();
                swap.loading_at.get_or_insert(now);
            },
        )
        .absolute()
        .size_full();
        let prepared = self.loading_mark.clone();
        let painted = self.loading_mark.clone();
        let mark = gpui::canvas(
            move |bounds, window, cx| {
                prepared.place(bounds, window);
                prepared.prepare(true, None, window, cx);
            },
            move |_, _, window, _| painted.paint(window),
        )
        .size_full();
        div()
            .debug_selector(|| "column-preview-waiting".into())
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(crate::feedback::spinner::GAP))
            .text_color(ink)
            .child(
                div()
                    .debug_selector(|| "column-preview-loading-mark".into())
                    .w(px(crate::feedback::spinner::HERO))
                    .h(px(crate::feedback::spinner::HERO))
                    .flex_none()
                    .child(mark),
            )
            .child(self.catalog.tr("pane.reading"))
            .child(loading_mark)
    }
}

#[cfg(test)]
#[path = "selection_preview_delay_tests.rs"]
mod delay_tests;
