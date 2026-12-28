//! Linux glibc heap tuning and page return (`mallopt` + `malloc_trim`).

// mallopt(3) M_MMAP_THRESHOLD, the value at /usr/include/malloc.h line 136.
const M_MMAP_THRESHOLD: i32 = -3;
// A 100,000-name arena and its span vector both cross 128 KiB, so both are served by mmap and both go back to the OS on free.
const THRESHOLD_BYTES: i32 = 131_072;
// mallopt(3) M_ARENA_MAX, the value at /usr/include/malloc.h line 141.
const M_ARENA_MAX: i32 = -8;

// std already links the system libc, so its two symbols are declared here rather than taking a crate.
unsafe extern "C" {
    fn mallopt(param: i32, value: i32) -> i32;
    fn malloc_trim(pad: usize) -> i32;
}

pub(super) fn pin_mmap_threshold() {
    let _ = unsafe { mallopt(M_MMAP_THRESHOLD, THRESHOLD_BYTES) };
}

pub(super) fn cap_arenas(max: i32) {
    let _ = unsafe { mallopt(M_ARENA_MAX, max.max(1)) };
}

pub(super) fn give_back() {
    let _ = unsafe { malloc_trim(0) };
}
