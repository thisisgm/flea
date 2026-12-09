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
