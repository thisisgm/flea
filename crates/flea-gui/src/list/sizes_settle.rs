use crate::state::Shell;
use gpui::{Context, Task, Window};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

pub(super) struct Pending {
    deadline: Rc<Cell<Instant>>,
    _task: Task<()>,
}

pub(super) fn arm(
    pending: &mut Option<Pending>,
    delay_ms: u64,
    side: usize,
    window: &Window,
    cx: &mut Context<Shell>,
) {
    let deadline = cx.background_executor().now() + Duration::from_millis(delay_ms);
    if let Some(pending) = pending {
        pending.deadline.set(deadline);
        return;
    }
    let deadline = Rc::new(Cell::new(deadline));
    let latest = Rc::clone(&deadline);
    let task = cx.spawn_in(window, async move |shell, cx| {
        loop {
            let executor = cx.background_executor();
            let wait = latest.get().saturating_duration_since(executor.now());
            if wait.is_zero() {
                break;
            }
            executor.timer(wait).await;
        }
        let _ = cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                let Some(host) = shell.panes[side].as_mut() else {
                    return;
                };
                host.sizes.task = None;
                if let Some(key) = host.sizes.key.clone() {
                    shell.ask_list_sizes(side, key, window, cx);
                }
            })
        });
    });
    *pending = Some(Pending {
        deadline,
        _task: task,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        backend::Backend,
        list::sizes::{State, SETTLE_MS},
        state::tests::shell_with,
        window::startup::View,
    };
    use flea::protocol::{Reply, RowFacts};
    use gpui::{px, size, TestAppContext};

    #[gpui::test]
    fn smooth_scroll_keeps_one_pending_size_walk_until_the_last_tick(cx: &mut TestAppContext) {
        let (backend, mut lines) = Backend::test_lines();
        let (shell, cx) = cx.add_window_view(|_, cx| {
            let mut shell = shell_with(backend, cx);
            shell.view = View::List;
            let host = shell.panes[0].as_mut().unwrap();
            let path = host.pane.path().to_owned();
            host.pane
                .receive(Reply::Listed { path, total: 80 })
                .unwrap();
            host.pane
                .receive(Reply::Rows {
                    start: 0,
                    listing: 3,
                    rows: (0..80)
                        .map(|row| RowFacts {
                            name: format!("folder-{row}"),
                            dir: true,
                            ..Default::default()
                        })
                        .collect(),
                })
                .unwrap();
            host.changed(&shell.locale);
            host.sizes = State::settled_fixture(host.pane.held.clone(), host.path.clone(), "");
            host.sizes.asked_sizes = true;
            shell
        });
        cx.simulate_resize(size(px(1050.), px(550.)));
        cx.run_until_parked();
        let timer = |cx: &gpui::VisualTestContext| {
            shell.read_with(cx, |shell, _| {
                shell.panes[0]
                    .as_ref()
                    .unwrap()
                    .sizes
                    .task
                    .as_ref()
                    .map(|task| task.deadline.clone())
            })
        };
        let original = timer(cx).expect("the visible folders have a settle pending");
        for tick in 1..=16 {
            cx.executor().advance_clock(Duration::from_millis(15));
            cx.update(|window, cx| {
                shell.update(cx, |shell, cx| {
                    shell.panes[0].as_mut().unwrap().pane.scroll_y = 10. * tick as f32;
                    shell.sync_list_sizes(0, window, cx);
                })
            });
            cx.run_until_parked();
            assert!(Rc::ptr_eq(&original, &timer(cx).unwrap()));
            assert!(!std::iter::from_fn(&mut lines).any(|line| line.contains(r#""c":"dirsize""#)));
        }
        cx.executor()
            .advance_clock(Duration::from_millis(SETTLE_MS - 1));
        cx.run_until_parked();
        assert!(timer(cx).is_some());
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.run_until_parked();
        assert!(timer(cx).is_none());
        assert_eq!(
            std::iter::from_fn(&mut lines)
                .filter(|line| line.contains(r#""c":"dirsize""#))
                .count(),
            1,
        );
    }
}
