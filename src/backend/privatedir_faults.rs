// The failures and the swap no test drive can produce on demand, one use each, on the test's own thread.
use super::*;
use std::cell::{Cell, RefCell};
use std::thread::LocalKey;

type Swap = Box<dyn FnOnce(&Path)>;
thread_local! {
    pub(crate) static IDENTIFY: Cell<Option<i32>> = const { Cell::new(None) };
    pub(crate) static UNLINK: Cell<Option<i32>> = const { Cell::new(None) };
    // Whether this thread's folders may stand in the ones the environment names.
    pub(crate) static OWN_ROOTS: Cell<bool> = const { Cell::new(false) };
    static MADE: RefCell<Option<Swap>> = const { RefCell::new(None) };
    static LINKED: RefCell<Option<Swap>> = const { RefCell::new(None) };
    static CLAIMED: RefCell<Option<Swap>> = const { RefCell::new(None) };
}

pub(super) fn take(slot: &'static LocalKey<Cell<Option<i32>>>) -> Option<io::Error> {
    slot.take().map(io::Error::from_raw_os_error)
}

// Runs `swap` on the next folder's own path once it is made and before it is opened.
pub(crate) fn after_mkdir(swap: impl FnOnce(&Path) + 'static) {
    MADE.set(Some(Box::new(swap)));
}

pub(super) fn made(at: &Path) {
    if let Some(swap) = MADE.take() {
        swap(at);
    }
}

// Runs `act` on the next item's new name once link(2) gave it that name and before the old one goes.
pub(crate) fn after_link(act: impl FnOnce(&Path) + 'static) {
    LINKED.set(Some(Box::new(act)));
}

pub(super) fn linked(at: &Path) {
    if let Some(act) = LINKED.take() {
        act(at);
    }
}

// Runs `act` on the next claimed item once leafclaim holds it and before it is judged.
pub(crate) fn after_claim(act: impl FnOnce(&Path) + 'static) {
    CLAIMED.set(Some(Box::new(act)));
}

pub(crate) fn claimed(at: &Path) {
    if let Some(act) = CLAIMED.take() {
        act(at);
    }
}
