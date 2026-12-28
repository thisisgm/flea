//! Cross-platform heap tuning and OS page return, dispatched cleanly per OS (`src/heap/{linux,windows,macos}.rs`).

#[cfg(target_os = "linux")]
#[path = "heap/linux.rs"]
mod os;

#[cfg(windows)]
#[path = "heap/windows.rs"]
mod os;

#[cfg(target_os = "macos")]
#[path = "heap/macos.rs"]
mod os;

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod os {
    pub(super) fn pin_mmap_threshold() {}
    pub(super) fn cap_arenas(_max: i32) {}
    pub(super) fn give_back() {}
}

/// Pins the allocator's large-allocation threshold so large listings return their pages to the OS on free.
pub fn pin_mmap_threshold() {
    os::pin_mmap_threshold();
}

/// Limits arenas for a process with few threads.
pub fn one_arena() {
    cap_arenas(1);
}

/// Limit allocator arenas before starting threads that would create them.
pub fn cap_arenas(max: i32) {
    os::cap_arenas(max);
}

/// Returns freed heap pages back to the operating system.
pub fn give_back() {
    let _ = GIVE_BACK_PROBE.try_with(|slot| {
        if let Some(probe) = slot.borrow().as_ref() {
            probe();
        }
    });
    os::give_back();
}

type GiveBackProbe = Option<Box<dyn Fn()>>;

thread_local! {
    static GIVE_BACK_PROBE: std::cell::RefCell<GiveBackProbe> = const { std::cell::RefCell::new(None) };
}

// The backend test binary links the library without cfg(test), so the probe lives here.
#[doc(hidden)]
pub fn with_give_back_probe<R>(probe: impl Fn() + 'static, run: impl FnOnce() -> R) -> R {
    struct Restore(GiveBackProbe);

    impl Drop for Restore {
        fn drop(&mut self) {
            GIVE_BACK_PROBE.with(|slot| {
                slot.replace(self.0.take());
            });
        }
    }

    let _restore = Restore(GIVE_BACK_PROBE.with(|slot| slot.replace(Some(Box::new(probe)))));
    run()
}
