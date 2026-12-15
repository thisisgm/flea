//! A window request started from App, run to its end on the test executor.
use gpui::{App, Task, TestAppContext};

/// Starts the opening task in App and blocks on the test executor until it resolves.
pub(crate) fn opened<R: 'static>(
    cx: &mut TestAppContext,
    open: impl FnOnce(&mut App) -> Task<R>,
) -> R {
    let task = cx.update(open);
    cx.foreground_executor().block_test(task)
}
