// mallopt(3) M_MMAP_THRESHOLD, the value at /usr/include/malloc.h line 136 on this box.
const M_MMAP_THRESHOLD: i32 = -3;
// A 100,000-name arena and its span vector both cross 128 KiB, so both are served by mmap and both go back to the OS on free.
const THRESHOLD_BYTES: i32 = 131072;

// mallopt(3) M_ARENA_MAX, the value at /usr/include/malloc.h line 141 on this box.
const M_ARENA_MAX: i32 = -8;

// std already links the system libc, so its two symbols are declared here rather than taking a crate.
unsafe extern "C" {
    fn mallopt(param: i32, value: i32) -> i32;
    fn malloc_trim(pad: usize) -> i32;
}

// Setting M_MMAP_THRESHOLD, M_TRIM_THRESHOLD or M_MMAP_MAX sets glibc's one no_dyn_threshold flag, so this stops the mmap ratchet that doubles the backend on a second large listing and freezes trim_threshold with it, the favourable direction; see AGENTS.md "The listing arena returns to the OS".
pub fn pin_mmap_threshold() {
    // corner: glibc 2.44 answers 1 for every parameter number here, including undefined ones, so there is no failure to report; see AGENTS.md.
    let _ = unsafe { mallopt(M_MMAP_THRESHOLD, THRESHOLD_BYTES) };
}

// Each glibc arena a helper thread opens keeps its pages after the thread ends; one arena serves a process with few threads.
pub fn one_arena() {
    cap_arenas(1);
}

/// Limit glibc arenas before starting threads that would create them.
pub fn cap_arenas(max: i32) {
    // corner: as above, glibc answers 1 whatever the parameter, so there is no failure to report.
    let _ = unsafe { mallopt(M_ARENA_MAX, max.max(1)) };
}

// With one arena, the blocks a picture's encoding freed stay inside [heap] below live ones; malloc_trim(3) returns their pages.
pub fn give_back() {
    let _ = GIVE_BACK_PROBE.try_with(|slot| {
        if let Some(probe) = slot.borrow().as_ref() {
            probe();
        }
    });
    let _ = unsafe { malloc_trim(0) };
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
