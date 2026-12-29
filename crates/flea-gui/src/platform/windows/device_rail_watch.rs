//! Event-driven Windows drive hotplug watcher for the DEVICES rail via a hidden message-only
//! window receiving `WM_DEVICECHANGE` (0% idle CPU, zero timer/sleep wakeups).

use async_channel::{bounded, Receiver, Sender};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Once,
};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, PostMessageW, RegisterClassW, SetWindowLongPtrW, GWLP_USERDATA, MSG,
    WM_DEVICECHANGE, WM_QUIT, WNDCLASSW,
};

pub(crate) const SETTLE: Duration = Duration::from_millis(150);

const DBT_DEVICEARRIVAL: usize = 0x8000;
const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;
const DBT_DEVNODES_CHANGED: usize = 0x0007;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WakeKind(u8);

impl WakeKind {
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const DEVICES: Self = Self(1);
    pub(crate) const MOUNTS: Self = Self(2);
    pub(crate) const ALL: Self = Self(3);
    pub(crate) fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }
    pub(crate) fn devices(self) -> bool {
        (self.0 & 1) != 0
    }
    pub(crate) fn mounts(self) -> bool {
        (self.0 & 2) != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WatchEvent {
    Armed,
    KernelOnly,
    Wake(WakeKind),
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DEVICECHANGE
        && matches!(
            wparam,
            DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE | DBT_DEVNODES_CHANGED
        )
    {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Sender<WatchEvent>;
        if !ptr.is_null() {
            let tx = unsafe { &*ptr };
            let _ = tx.try_send(WatchEvent::Wake(WakeKind::DEVICES));
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn class_name_w() -> Vec<u16> {
    OsStr::new("FleaDeviceChangeSink")
        .encode_wide()
        .chain(Some(0))
        .collect()
}

pub(crate) struct DeviceWatch {
    stopped: Arc<AtomicBool>,
    hwnd_raw: Arc<AtomicUsize>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DeviceWatch {
    pub(crate) fn exit_flag(&self) -> Arc<AtomicBool> {
        self.stopped.clone()
    }

    pub(crate) fn start() -> (Self, Receiver<WatchEvent>) {
        let (tx, rx) = bounded(8);
        let stopped = Arc::new(AtomicBool::new(false));
        let hwnd_raw = Arc::new(AtomicUsize::new(0));
        let stop_bg = stopped.clone();
        let hwnd_bg = hwnd_raw.clone();

        let thread = std::thread::Builder::new()
            .name("flea-win-drives-watch".into())
            .spawn(move || {
                static REG: Once = Once::new();
                let cls = class_name_w();
                let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
                REG.call_once(|| {
                    let wc = WNDCLASSW {
                        style: 0,
                        lpfnWndProc: Some(wnd_proc),
                        cbClsExtra: 0,
                        cbWndExtra: 0,
                        hInstance: hinst,
                        hIcon: std::ptr::null_mut(),
                        hCursor: std::ptr::null_mut(),
                        hbrBackground: std::ptr::null_mut(),
                        lpszMenuName: std::ptr::null(),
                        lpszClassName: cls.as_ptr(),
                    };
                    unsafe { RegisterClassW(&wc) };
                });

                // Hidden unshown top-level window (message-only HWND_MESSAGE windows do not receive broadcast WM_DEVICECHANGE).
                let hwnd = unsafe {
                    CreateWindowExW(
                        0,
                        cls.as_ptr(),
                        std::ptr::null(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        hinst,
                        std::ptr::null(),
                    )
                };
                if hwnd.is_null() {
                    let _ = tx.try_send(WatchEvent::Armed);
                    return;
                }

                let tx_box = Box::into_raw(Box::new(tx.clone()));
                unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, tx_box as isize) };
                hwnd_bg.store(hwnd as usize, Ordering::Release);
                let _ = tx.try_send(WatchEvent::Armed);

                if !stop_bg.load(Ordering::Acquire) {
                    let mut msg: MSG = unsafe { std::mem::zeroed() };
                    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                        if stop_bg.load(Ordering::Acquire) {
                            break;
                        }
                        unsafe { DispatchMessageW(&msg) };
                    }
                }

                hwnd_bg.store(0, Ordering::Release);
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    DestroyWindow(hwnd);
                    drop(Box::from_raw(tx_box));
                }
            })
            .ok();

        (
            Self {
                stopped,
                hwnd_raw,
                thread,
            },
            rx,
        )
    }
}

impl Drop for DeviceWatch {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        let hwnd = self.hwnd_raw.load(Ordering::Acquire) as HWND;
        if !hwnd.is_null() {
            unsafe { PostMessageW(hwnd, WM_QUIT, 0, 0) };
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}
