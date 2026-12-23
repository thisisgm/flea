//! A panic hands the terminal back before its report prints, so the report lands on the shell's screen and stays there.
use std::io::Write as _;
use std::os::fd::FromRawFd as _;
use std::sync::{Mutex, MutexGuard, Once};
use std::thread::ThreadId;

struct Held {
    owner: ThreadId,
    saved: String,
    keyboard: bool,
    reports: Vec<String>,
}
static HELD: Mutex<Option<Held>> = Mutex::new(None);

fn held() -> MutexGuard<'static, Option<Held>> {
    HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
// The screen is about to be taken by this thread; saved is the stty mode to hand back.
pub fn hold(saved: &str) {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if report(info) {
                previous(info);
            }
        }));
    });
    *held() = Some(Held {
        owner: std::thread::current().id(),
        saved: saved.to_owned(),
        keyboard: false,
        reports: Vec::new(),
    });
}
pub fn keyboard_pushed() {
    if let Some(held) = held().as_mut() {
        held.keyboard = true;
    }
}
// The reports other threads left while the screen was held, or None once a panic has already handed it back.
pub fn release() -> Option<Vec<String>> {
    held().take().map(|held| held.reports)
}
// True when the report may print now: no screen is held, or this panic just handed it back.
fn report(info: &std::panic::PanicHookInfo<'_>) -> bool {
    let mut slot = held();
    let Some(screen) = slot.as_mut() else {
        return true;
    };
    let thread = std::thread::current();
    // Another thread's panic leaves the interface running, so its report waits for the shell's screen.
    if thread.id() != screen.owner {
        let name = thread.name().unwrap_or("<unnamed>");
        screen.reports.push(format!("thread '{name}' {info}"));
        return false;
    }
    let (saved, keyboard) = (std::mem::take(&mut screen.saved), screen.keyboard);
    *slot = None;
    drop(slot);
    // Straight to fd 1: this thread may have panicked while it held std's stdout lock.
    let mut stdout = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(1) });
    let _ = stdout.write_all(&super::closing(keyboard));
    let _ = std::process::Command::new("stty").arg(saved).status();
    true
}
