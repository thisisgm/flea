#[cfg(not(test))]
pub(crate) use flea::heap::give_back;

#[cfg(test)]
thread_local! {
    static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn give_back() {
    CALLS.set(CALLS.get() + 1);
}

#[cfg(test)]
pub(crate) fn calls() -> usize {
    CALLS.get()
}
