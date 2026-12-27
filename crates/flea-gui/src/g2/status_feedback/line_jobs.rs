//! The footer control follows the operation view that owns the Jobs card.
use super::{Ink, MessageLine};
use crate::{g2::file_ops::host::Overlay, list::Palette};
use flea::ui_logic_file_ops::jobs;
use gpui::{div, prelude::*, Context, Entity, SharedString, Stateful, Subscription, WeakEntity};

#[derive(Default)]
pub(super) struct JobsStrip {
    view: Option<WeakEntity<Overlay>>,
    watch: Option<Subscription>,
    words: Option<Words>,
}

#[derive(PartialEq, Eq)]
struct Words {
    head: SharedString,
    suffix: SharedString,
    label: SharedString,
    folded: bool,
    failed: bool,
}

impl MessageLine {
    pub(crate) fn has_jobs(&self) -> bool {
        self.jobs.words.is_some()
    }

    pub(crate) fn follow_jobs(&mut self, view: Option<&Entity<Overlay>>, cx: &mut Context<Self>) {
        let weak = view.map(Entity::downgrade);
        if self.jobs.view == weak {
            return;
        }
        self.jobs.view = weak;
        self.jobs.watch = view.map(|view| cx.observe(view, |line, _, cx| line.refresh_jobs(cx)));
        self.refresh_jobs(cx);
        cx.notify();
    }

    pub(super) fn refresh_jobs(&mut self, cx: &mut Context<Self>) {
        let words = self.jobs.view.as_ref().and_then(|view| {
            let view = view.upgrade()?;
            let view = view.read(cx);
            if view.modal(cx) {
                return None;
            }
            let jobs = view.ready_jobs(cx);
            if !jobs.visible() {
                return None;
            }
            let failed = jobs.unfinished() == 0;
            let (head, suffix) = jobs::strip(&self.catalog, &jobs).unwrap_or_default();
            let count = if failed {
                jobs.blocks().count()
            } else {
                jobs.unfinished()
            };
            let count = flea::ui_logic_file_ops::n(count as u64);
            Some(Words {
                head: head.into(),
                suffix: suffix.into(),
                label: self.catalog.trn("jobs.count", count).into(),
                folded: jobs.folded,
                failed,
            })
        });
        if self.jobs.words != words {
            self.jobs.words = words;
            cx.notify();
        }
    }

    pub(super) fn jobs_control(
        &self,
        palette: &Palette,
        ink: Ink,
        text: impl Fn(&'static str, SharedString, gpui::Hsla) -> gpui::Div,
    ) -> Option<Stateful<gpui::Div>> {
        let words = self.jobs.words.as_ref()?;
        let view = self.jobs.view.clone()?;
        let row = if words.failed {
            text("jobs", words.label.clone(), ink.error).flex_none()
        } else if self.drawn.primary.is_empty() {
            let row = div()
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .whitespace_nowrap()
                .flex_shrink(1.)
                .min_w_0()
                .overflow_hidden()
                .child(
                    text("primary", words.head.clone(), ink.foreground)
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis_middle(),
                )
                .when(!words.suffix.is_empty(), |row| {
                    row.child(
                        div()
                            .text_color(ink.muted)
                            .flex_none()
                            .child(words.suffix.clone()),
                    )
                });
            self.painted.watch(row, "jobs", words.label.clone())
        } else {
            text("jobs", words.label.clone(), ink.muted).flex_none()
        };
        let row = row.id("fb1-jobs").debug_selector(|| "fb1-jobs".into());
        Some(
            crate::accessibility::button(row, words.label.clone(), None, true)
                .aria_expanded(!words.folded)
                .map(|row| crate::controls::toolbar(row, palette.controls))
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| {
                        if !view.modal(cx) && view.model.jobs.visible() {
                            view.fold_jobs(cx);
                        }
                    });
                }),
        )
    }
}
