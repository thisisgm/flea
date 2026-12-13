use crate::{list::pane::Pane, state::Shell};
use gpui::{Context, Task, Window};
use std::time::Duration;

const RAPID_MS: u64 = 120;
const SETTLE_MS: u64 = 80;

#[derive(Default)]
pub(crate) struct CursorSettle {
    last: Option<(usize, u64)>,
    target: Option<(usize, usize, u64)>,
    task: Option<(u64, Task<()>)>,
}

impl CursorSettle {
    pub(crate) fn step(&mut self, pane: &Pane) {
        self.record(pane.held.listing, pane.cursor, pane.now());
    }

    fn record(&mut self, listing: usize, row: usize, now: u64) {
        self.target = self
            .last
            .filter(|&(old_listing, at)| {
                listing == old_listing && now.saturating_sub(at) <= RAPID_MS
            })
            .map(|_| (listing, row, now.saturating_add(SETTLE_MS)));
        self.last = Some((listing, now));
    }

    fn due(&self, listing: usize, row: usize, now: u64) -> Option<u64> {
        self.target
            .filter(|&(generation, index, until)| {
                (listing, row) == (generation, index) && now < until
            })
            .map(|(_, _, until)| until)
    }

    pub(crate) fn waiting(&self, pane: &Pane) -> bool {
        self.due(pane.held.listing, pane.cursor, pane.now())
            .is_some()
    }
}

impl Shell {
    pub(crate) fn arm_cursor_settle(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.view != crate::window::startup::View::Columns {
            return;
        }
        for (side, host) in self.panes.iter_mut().take(1).enumerate() {
            let Some(host) = host else { continue };
            let now = host.pane.now();
            let settle = &mut host.input.cursor_settle;
            let Some(due) = settle.due(host.pane.held.listing, host.pane.cursor, now) else {
                settle.task = None;
                continue;
            };
            if settle.task.as_ref().is_some_and(|(armed, _)| *armed == due) {
                continue;
            }
            settle.task = Some((
                due,
                cx.spawn_in(window, async move |shell, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(due - now))
                        .await;
                    let _ = shell.update(cx, |shell, cx| {
                        if let Some(host) = shell.panes[side].as_mut() {
                            host.input.cursor_settle.task = None;
                        }
                        cx.notify();
                    });
                }),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_tap_is_immediate_and_rapid_steps_release_only_the_last_target() {
        let mut settle = CursorSettle::default();
        settle.record(1, 1, 0);
        assert_eq!(settle.due(1, 1, 0), None);
        for (row, at) in [(2, 120), (3, 139), (4, 158)] {
            settle.record(1, row, at);
            assert_eq!(settle.due(1, row - 1, at), None);
            assert_eq!(settle.due(1, row, at + 79), Some(at + 80));
            assert_eq!(settle.due(1, row, at + 80), None);
        }
        assert_eq!(settle.due(2, 4, 180), None);
        settle.record(1, 5, 279);
        assert_eq!(settle.due(1, 5, 279), None);
    }
}
