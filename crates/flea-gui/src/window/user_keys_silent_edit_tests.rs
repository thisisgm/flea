use super::{fs, read, Path};
use crate::window::user_keys_tests::await_keys;
use std::os::fd::AsRawFd;

pub(super) fn silent_edit(path: &Path, text: &str) -> fs::File {
    use std::ffi::{c_int, c_void};
    // SAFETY: The declarations match the Linux libc mmap and munmap ABI.
    unsafe extern "C" {
        fn mmap(
            address: *mut c_void,
            length: usize,
            protection: c_int,
            flags: c_int,
            fd: c_int,
            offset: i64,
        ) -> *mut c_void;
        fn munmap(address: *mut c_void, length: usize) -> c_int;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    assert!(!text.is_empty());
    assert_eq!(file.metadata().unwrap().len(), text.len() as u64);
    // Shared mmap bypasses inotify. Retry on coarse clocks until the reader sees a new stamp.
    let (stamp, _, _) = read(path, None).unwrap();
    const PROT_WRITE: c_int = 2;
    const MAP_SHARED: c_int = 1;
    await_keys(|| {
        // SAFETY: file stays open and writable, offset zero is aligned, and text spans the nonempty file.
        let address = unsafe {
            mmap(
                std::ptr::null_mut(),
                text.len(),
                PROT_WRITE,
                MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        assert_ne!(
            address as usize,
            usize::MAX,
            "mmap: {}",
            std::io::Error::last_os_error()
        );
        // SAFETY: The successful mapping is writable for text.len() bytes and disjoint from text.
        unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), address.cast(), text.len()) };
        // SAFETY: address and text.len() identify the live mapping returned above, with no surviving references.
        let unmapped = unsafe { munmap(address, text.len()) };
        assert_eq!(unmapped, 0);
        read(path, stamp).is_some()
    });
    // Hold the descriptor through the assertions because closing it would send IN_CLOSE_WRITE.
    file
}
