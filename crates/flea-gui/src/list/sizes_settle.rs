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
            shell.update(cx, |shell, cx| shell.ask_list_sizes(side, window, cx))
        });
    });
    *pending = Some(Pending {
        deadline,
        _task: task,
    });
}
