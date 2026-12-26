//! Ends a start that opens no window while another thread may still be loading the graphics driver.
use std::io::Write;

// The status Rust gives a process whose main thread panicked.
const PANICKED: i32 = 101;

unsafe extern "C" {
    fn _exit(status: i32) -> !;
}

/// Runs no exit handler and no library destructor: they free what a thread inside the driver still uses.
pub(crate) fn end(status: i32) -> ! {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    // SAFETY: _exit takes any status, touches no memory of this process and never returns.
    unsafe { _exit(status) }
}

/// Held by main, so a panic ends the same way once the unwinding has dropped the server and the backends.
/// GPUI panics when it cannot reach the display.
pub(crate) struct EndOnPanic;

impl Drop for EndOnPanic {
    fn drop(&mut self) {
        if std::thread::panicking() {
            end(PANICKED);
        }
    }
}

#[cfg(test)]
#[path = "refusal_tests.rs"]
pub(crate) mod tests;
