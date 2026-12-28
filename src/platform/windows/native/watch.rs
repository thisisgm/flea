//! A folder watch on `ReadDirectoryChangesW`. The kernel keeps collecting between reads, so a burst is one
//! notice at its start and one at its end rather than one per file.
use super::with_long;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Arc;
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
    FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

const CHANGES: u32 = FILE_NOTIFY_CHANGE_FILE_NAME
    | FILE_NOTIFY_CHANGE_DIR_NAME
    | FILE_NOTIFY_CHANGE_SIZE
    | FILE_NOTIFY_CHANGE_LAST_WRITE
    | FILE_NOTIFY_CHANGE_ATTRIBUTES;
/// The quiet after each notice.
const SETTLE_MS: u32 = 150;
const RECORD_WORDS: usize = 4 * 1024 / 4;

pub struct Watch {
    stop: Arc<OwnedHandle>,
    thread: Option<JoinHandle<()>>,
}

fn event(manual: bool) -> Option<OwnedHandle> {
    let event = unsafe { CreateEventW(std::ptr::null(), i32::from(manual), 0, std::ptr::null()) };
    (!event.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(event) })
}

/// One outstanding read. The kernel writes to both parts until it completes, so they live on the heap and
/// are only freed after it has.
struct Pending {
    overlapped: OVERLAPPED,
    records: [u32; RECORD_WORDS],
}

fn ask(dir: &OwnedHandle, ready: &OwnedHandle, pending: &mut Pending) -> bool {
    pending.overlapped = unsafe { std::mem::zeroed() };
    pending.overlapped.hEvent = ready.as_raw_handle();
    let asked = unsafe {
        ReadDirectoryChangesW(
            dir.as_raw_handle(),
            pending.records.as_mut_ptr().cast(),
            (RECORD_WORDS * 4) as u32,
            0,
            CHANGES,
            std::ptr::null_mut(),
            &mut pending.overlapped,
            None,
        )
    };
    asked != 0
}

impl Watch {
    pub fn start(dir: &Path, mut changed: impl FnMut() + Send + 'static) -> Option<Self> {
        let handle = with_long(dir, |wide| unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        });
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let dir = unsafe { OwnedHandle::from_raw_handle(handle) };
        let (stop, ready) = (Arc::new(event(true)?), event(false)?);
        let stopped = Arc::clone(&stop);
        let (armed, wait) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("flea-watch".into())
            .spawn(move || {
                let mut pending = Box::new(Pending {
                    overlapped: unsafe { std::mem::zeroed() },
                    records: [0; RECORD_WORDS],
                });
                let mut asked = ask(&dir, &ready, &mut pending);
                let _ = armed.send(());
                let handles = [stopped.as_raw_handle(), ready.as_raw_handle()];
                while asked {
                    let woke = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                    let mut bytes = 0u32;
                    if woke != WAIT_OBJECT_0 + 1 {
                        // Cancelled and waited for: the kernel must be done with the buffer before it is freed.
                        unsafe {
                            CancelIoEx(dir.as_raw_handle(), &pending.overlapped);
                            GetOverlappedResult(
                                dir.as_raw_handle(),
                                &pending.overlapped,
                                &mut bytes,
                                1,
                            );
                        }
                        return;
                    }
                    if unsafe {
                        GetOverlappedResult(dir.as_raw_handle(), &pending.overlapped, &mut bytes, 0)
                    } == 0
                    {
                        // The folder itself is gone; the listing should hear of that too.
                        return changed();
                    }
                    changed();
                    if unsafe { WaitForSingleObject(stopped.as_raw_handle(), SETTLE_MS) }
                        == WAIT_OBJECT_0
                    {
                        return;
                    }
                    asked = ask(&dir, &ready, &mut pending);
                }
            });
        let thread = thread.ok()?;
        // The kernel records changes from the first ask on, so the caller may read the folder after this.
        let _ = wait.recv();
        Some(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe { SetEvent(self.stop.as_raw_handle()) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
