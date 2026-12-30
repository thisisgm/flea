use super::Overlay;
use gpui::{App, Context, Empty, IntoElement, Render, Task, Window};
use std::time::Duration;

pub(super) struct Wake {
    due: u64,
    state_due: Option<u64>,
    _task: Task<()>,
}

// Sampled rates change only the Jobs card. The file pane reads the overlay's operation state.
pub(super) struct RateFrame;

impl Render for RateFrame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Overlay {
    // One timer for pending operations, confirmation checks and rate samples.
    pub fn schedule(&mut self, cx: &mut Context<Self>) {
        let now = self.now(cx);
        self.progress.observe(&self.model, now);
        let state_due = self
            .model
            .due()
            .into_iter()
            .chain(self.progress.state_due(now))
            .min();
        let Some(due) = state_due
            .into_iter()
            .chain(self.progress.rate_due(now))
            .min()
        else {
            self.beat = None;
            return;
        };
        if self
            .beat
            .as_ref()
            .is_some_and(|wake| wake.due == due && wake.state_due == state_due)
        {
            return;
        }
        let wait = Duration::from_millis(due.saturating_sub(now));
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.beat = None;
                let now = this.now(cx);
                this.model.tick(&this.catalog, now);
                if state_due.is_none_or(|deadline| now < deadline)
                    && let Some(frame) = &this.rate_frame
                {
                    App::notify(cx, frame.entity_id());
                } else {
                    cx.notify();
                }
                this.schedule(cx);
            });
        });
        self.beat = Some(Wake {
            due,
            state_due,
            _task: task,
        });
    }
}
