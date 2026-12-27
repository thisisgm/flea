//! The footer control follows the operation view that owns the Jobs card.
use super::{Ink, MessageLine};
use crate::{g2::file_ops::host::Overlay, list::Palette};
use flea::ui_logic_file_ops::jobs;
use gpui::{
    div, prelude::*, px, Context, Entity, EntityId, SharedString, Stateful, Subscription,
    WeakEntity,
};

pub(crate) const JOBS_PAD_X: f32 = 5.;

#[derive(Default)]
pub(super) struct JobsStrip {
    view: Option<WeakEntity<Overlay>>,
    watch: Option<Subscription>,
    stamp: Option<Stamp>,
    words: Option<Words>,
}

#[derive(PartialEq, Eq)]
struct Stamp {
    view: EntityId,
    ready: (u64, bool),
    folded: bool,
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
    pub(super) fn jobs_label(&self) -> Option<&str> {
        self.jobs.words.as_ref().map(|words| words.label.as_ref())
    }

    pub(crate) fn follow_jobs(&mut self, view: Option<&Entity<Overlay>>, cx: &mut Context<Self>) {
        let weak = view.map(Entity::downgrade);
        if self.jobs.view == weak {
            return;
        }
        self.jobs.view = weak;
        self.jobs.watch =
            view.map(|view| cx.observe(view, |line, _, cx| line.refresh_jobs(false, cx)));
        self.refresh_jobs(false, cx);
        cx.notify();
    }

    pub(super) fn refresh_jobs(&mut self, catalog_changed: bool, cx: &mut Context<Self>) {
        let view = self.jobs.view.as_ref().and_then(WeakEntity::upgrade);
        let visible = view.as_ref().and_then(|entity| {
            let view = entity.read(cx);
            (!view.modal(cx)).then_some((entity.entity_id(), view))
        });
        let stamp = visible.map(|(id, view)| Stamp {
            view: id,
            ready: view.ready_jobs_revision(cx),
            folded: view.jobs_folded(),
        });
        if !catalog_changed && self.jobs.stamp == stamp {
            return;
        }
        let words = visible.and_then(|(_, view)| {
            let mut head = None;
            let mut running = 0;
            let mut failed = 0;
            #[cfg(test)]
            super::bump(&self.counters.jobs_rebuilds);
            for row in view.ready_jobs(cx) {
                match jobs::state(row) {
                    jobs::State::Waiting | jobs::State::Running => {
                        head = Some(row);
                        running += 1;
                    }
                    jobs::State::Failed => failed += 1,
                    jobs::State::Done => {}
                }
            }
            let count = if running > 0 { running } else { failed };
            if count == 0 {
                return None;
            }
            let (title, suffix) = head.map_or_else(
                || (String::new(), String::new()),
                |head| jobs::strip_words(&self.catalog, head, running),
            );
            let count = flea::ui_logic_file_ops::n(count as u64);
            Some(Words {
                head: title.into(),
                suffix: suffix.into(),
                label: self.catalog.trn("jobs.count", count).into(),
                folded: view.jobs_folded(),
                failed: head.is_none(),
            })
        });
        self.jobs.stamp = stamp;
        if self.jobs.words != words {
            self.jobs.words = words;
            cx.notify();
        }
    }

    pub(super) fn jobs_control(
        &self,
        palette: &Palette,
        radius: f32,
        ink: Ink,
        text: impl Fn(&'static str, SharedString, gpui::Hsla) -> gpui::Div,
    ) -> Option<Stateful<gpui::Div>> {
        let words = self.jobs.words.as_ref()?;
        let view = self.jobs.view.clone()?;
        let show_head = !words.failed && self.drawn.primary.is_empty();
        let label = if show_head {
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
                            .font_family(self.typeface.font.family.clone())
                            .text_size(self.typeface.caption)
                            .text_color(ink.muted)
                            .flex_none()
                            .child(words.suffix.clone()),
                    )
                });
            self.painted.watch(row, "jobs", words.label.clone())
        } else {
            let color = if words.failed { ink.error } else { ink.muted };
            text("jobs", words.label.clone(), color).flex_none()
        };
        let pad = px(JOBS_PAD_X);
        let row = div()
            .id("fb1-jobs")
            .debug_selector(|| "fb1-jobs".into())
            .flex()
            .items_center()
            .min_h(px(crate::controls::HIT_MIN))
            .min_w_0()
            .when(!show_head, |row| row.flex_none().ml(-pad))
            .px(pad)
            .rounded(px(crate::controls::control_radius(
                radius,
                crate::controls::Radius::Small,
            )))
            .child(label);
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
