use gpui::BackgroundExecutor;
use std::cell::RefCell;

// Keys are the in-place Rc<Held> addresses; registered values stay inside their Rc until Drop runs.
thread_local! {
    static ON_DROP: RefCell<Vec<(*const (), BackgroundExecutor)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn schedule_give_back(executor: &BackgroundExecutor) {
    executor.spawn(async { give_back() }).detach();
}

pub(crate) fn trim_on_drop(key: *const (), executor: &BackgroundExecutor) {
    let _ = ON_DROP.try_with(|pending| {
        let mut pending = pending.borrow_mut();
        if !pending.iter().any(|(at, _)| *at == key) {
            pending.push((key, executor.clone()));
        }
    });
}

pub(crate) fn finish_drop(key: *const ()) {
    let executor = ON_DROP
        .try_with(|pending| {
            let mut pending = pending.borrow_mut();
            if pending.is_empty() {
                return None;
            }
            let at = pending.iter().position(|(entry, _)| *entry == key)?;
            Some(pending.swap_remove(at).1)
        })
        .ok()
        .flatten();
    if let Some(executor) = executor {
        schedule_give_back(&executor);
    }
}

#[cfg(not(test))]
use flea::heap::give_back;

#[cfg(test)]
thread_local! {
    static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn give_back() {
    CALLS.set(CALLS.get() + 1);
}

#[cfg(test)]
pub(crate) fn calls() -> usize {
    CALLS.get()
}

const DECODE_TRIM_QUIET: std::time::Duration = std::time::Duration::from_millis(250);

// Decode leases cover background work that can outlive a cancelled viewport request.
#[derive(Default)]
struct DecodeBurst(std::sync::Arc<std::sync::Mutex<DecodeState>>);
impl gpui::Global for DecodeBurst {}

#[derive(Default)]
struct DecodeState {
    active: usize,
    timer: Option<gpui::Task<()>>,
}

pub(crate) struct DecodeLease {
    state: std::sync::Arc<std::sync::Mutex<DecodeState>>,
    executor: BackgroundExecutor,
}

pub(crate) fn begin_decode(app: &mut gpui::App) -> std::sync::Arc<DecodeLease> {
    let executor = app.background_executor().clone();
    let state = app.default_global::<DecodeBurst>().0.clone();
    {
        let mut burst = state.lock().unwrap_or_else(|poison| poison.into_inner());
        burst.active += 1;
        burst.timer = None;
    }
    std::sync::Arc::new(DecodeLease { state, executor })
}

/// Returns freed picture buffers once, after the evictions and decodes around them go quiet.
pub(crate) fn give_back_when_quiet(app: &mut gpui::App) {
    drop(begin_decode(app));
}

impl Drop for DecodeLease {
    fn drop(&mut self) {
        let mut burst = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        burst.active -= 1;
        if burst.active == 0 {
            let executor = self.executor.clone();
            burst.timer = Some(self.executor.spawn(async move {
                executor.timer(DECODE_TRIM_QUIET).await;
                schedule_give_back(&executor);
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use std::time::Duration;

    #[gpui::test]
    fn thumbnail_decode_trims_once_after_the_last_lease_and_quiet_period(cx: &mut TestAppContext) {
        let before = calls();
        let first = cx.update(begin_decode);
        let second = cx.update(begin_decode);
        drop(first);
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(calls(), before);

        drop(second);
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(150));
        let resumed = cx.update(begin_decode);
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(calls(), before);

        drop(resumed);
        cx.run_until_parked();
        cx.executor().advance_clock(DECODE_TRIM_QUIET);
        cx.run_until_parked();
        assert_eq!(calls(), before + 1);
        cx.executor().advance_clock(Duration::from_secs(10));
        cx.run_until_parked();
        assert_eq!(calls(), before + 1);
    }
}
