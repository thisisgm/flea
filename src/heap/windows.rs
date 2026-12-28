//! Windows heap compaction and working-set trim (`HeapCompact` + `SetProcessWorkingSetSize`).

use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};

pub(super) fn pin_mmap_threshold() {}

pub(super) fn cap_arenas(_max: i32) {}

pub(super) fn give_back() {
    unsafe {
        let heap = GetProcessHeap();
        if !heap.is_null() {
            let _ = HeapCompact(heap, 0);
        }
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}
