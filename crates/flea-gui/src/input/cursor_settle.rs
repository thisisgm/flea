use crate::{list::pane::Pane, state::Shell};
use gpui::{Context, Task, Window};
use std::time::Duration;

const RAPID_MS: u64 = 120;
pub(crate) const SETTLE_MS: u64 = 80;

#[derive(Default)]
pub(crate) struct CursorSettle {
    last: Option<(usize, u64, bool)>,
    target: Option<(usize, usize, u64)>,
    task: Option<(u64, Task<()>)>,
}

impl CursorSettle {
    pub(crate) fn step(&mut self, pane: &Pane) {
        self.record(pane.held.listing, pane.cursor, pane.now());
    }

    fn record(&mut self, listing: usize, row: usize, now: u64) {
        let rapid = self.last.filter(|&(old_listing, at, _)| {
            listing == old_listing && now.saturating_sub(at) <= RAPID_MS
        });
        self.target = rapid
            .filter(|&(_, _, consecutive)| consecutive)
            .map(|_| (listing, row, now.saturating_add(SETTLE_MS)));
        self.last = Some((listing, now, rapid.is_some()));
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
        for (side, host) in self.panes.iter_mut().enumerate() {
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
        settle.record(1, 2, 120);
        assert_eq!(settle.due(1, 2, 120), None);
        for (row, at) in [(3, 139), (4, 158)] {
            settle.record(1, row, at);
            assert_eq!(settle.due(1, row - 1, at), None);
            assert_eq!(settle.due(1, row, at + 79), Some(at + 80));
            assert_eq!(settle.due(1, row, at + 80), None);
        }
        assert_eq!(settle.due(2, 4, 180), None);
        settle.record(1, 5, 279);
        assert_eq!(settle.due(1, 5, 279), None);
    }

    #[gpui::test]
    fn settle_timer_arms_in_list_and_on_duals_secondary(cx: &mut gpui::TestAppContext) {
        use crate::window::startup::View;

        cx.update(crate::state::constructor_fixture::isolated_services);
        let (backend, requests) = crate::backend::Backend::test_channel();
        let (shell, cx) = cx.add_window_view(|_, cx| {
            cx.on_release(move |_, _| drop(requests)).detach();
            crate::state::tests::shell_with(backend, cx)
        });
        for (view, side) in [(View::List, 0), (View::Dual, 1)] {
            cx.update(|window, app| {
                shell.update(app, |shell, cx| {
                    shell.set_view(view, window, cx);
                    let host = shell.panes[side].as_mut().unwrap();
                    host.input.cursor_settle.step(&host.pane);
                    host.input.cursor_settle.step(&host.pane);
                    assert!(!host.input.cursor_settle.waiting(&host.pane));
                    host.input.cursor_settle.step(&host.pane);
                    assert!(host.input.cursor_settle.waiting(&host.pane));
                    shell.arm_cursor_settle(window, cx);
                    assert!(shell.panes[side]
                        .as_ref()
                        .unwrap()
                        .input
                        .cursor_settle
                        .task
                        .is_some());
                })
            });
            cx.run_until_parked();
            cx.executor()
                .advance_clock(Duration::from_millis(SETTLE_MS));
            cx.run_until_parked();
            shell.read_with(cx, |shell, _| {
                let host = shell.panes[side].as_ref().unwrap();
                assert!(!host.input.cursor_settle.waiting(&host.pane));
                assert!(host.input.cursor_settle.task.is_none());
            });
        }
    }
}
