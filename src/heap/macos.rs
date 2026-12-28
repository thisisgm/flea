//! macOS libmalloc zone pressure relief (`malloc_zone_pressure_relief`).

use std::ffi::c_void;

unsafe extern "C" {
    fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
}

pub(super) fn pin_mmap_threshold() {}

pub(super) fn cap_arenas(_max: i32) {}

pub(super) fn give_back() {
    // Passing NULL relieves every malloc zone in the process; goal = 0 releases as much as possible.
    let _ = unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
}
