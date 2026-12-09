use gpui::BackgroundExecutor;

pub(crate) fn schedule_give_back(executor: &BackgroundExecutor) {
    executor.spawn(async { give_back() }).detach();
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
