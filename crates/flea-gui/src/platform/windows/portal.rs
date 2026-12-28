//! Native Windows desktop appearance reader and live watcher matching `presentation::portal`.
//! Reads Windows Light/Dark preference (`AppsUseLightTheme`), DWM accent colour (`AccentColor`),
//! and High Contrast state, and watches registry changes live via `RegNotifyChangeKeyValue`.

use super::{diagnostics::Diagnostics, wake::Signal};
use flea::desktop_theme::{PortalAppearance, CONTRAST_HIGH, SCHEME_DARK, SCHEME_LIGHT};
use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
    KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, INFINITE,
};

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn reg_read_dword(subkey: &str, value: &str) -> Option<u32> {
    let subkey_w = to_wide(subkey);
    let value_w = to_wide(value);
    let mut data = 0u32;
    let mut bytes = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            value_w.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut u32 as *mut _,
            &mut bytes,
        )
    };
    (status == 0).then_some(data)
}

fn reg_read_string(subkey: &str, value: &str) -> Option<String> {
    let subkey_w = to_wide(subkey);
    let value_w = to_wide(value);
    let mut buf = [0u16; 64];
    let mut bytes = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            value_w.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

fn read_windows_appearance() -> PortalAppearance {
    let scheme = match reg_read_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    ) {
        Some(1) => SCHEME_LIGHT,
        _ => SCHEME_DARK,
    };

    // Windows DWM AccentColor is stored as 0xAABBGGRR.
    let accent = reg_read_dword(r"Software\Microsoft\Windows\DWM", "AccentColor").map(|v| {
        [
            (v & 0xff) as u8,
            ((v >> 8) & 0xff) as u8,
            ((v >> 16) & 0xff) as u8,
        ]
    });

    // HCF_HIGHCONTRASTON = 0x1 in Control Panel\Accessibility\HighContrast\Flags.
    let contrast = reg_read_string(r"Control Panel\Accessibility\HighContrast", "Flags")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|flags| (flags & 1) != 0)
        .map_or(0, |_| CONTRAST_HIGH);

    PortalAppearance {
        scheme,
        accent,
        contrast,
    }
}

fn write_cache(path: &Path, appearance: PortalAppearance) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, appearance.cache_text());
}

pub(super) fn cached(path: &Path) -> Option<PortalAppearance> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| PortalAppearance::from_cache(&text))
}

struct SendHandle(usize);
impl SendHandle {
    fn from_handle(h: HANDLE) -> Self {
        Self(h as usize)
    }
    fn raw(&self) -> HANDLE {
        self.0 as HANDLE
    }
}

pub(super) struct Worker {
    stop: Arc<AtomicBool>,
    stop_event: SendHandle,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if !self.stop_event.raw().is_null() {
            unsafe { SetEvent(self.stop_event.raw()) };
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        if !self.stop_event.raw().is_null() {
            unsafe { CloseHandle(self.stop_event.raw()) };
        }
    }
}

pub(super) struct Initial(Option<PortalAppearance>);

impl Initial {
    pub(super) fn wait(self) -> Option<PortalAppearance> {
        self.0
    }
}

pub(super) fn start(
    path: PathBuf,
    previous: Option<PortalAppearance>,
    sender: async_channel::Sender<Signal>,
    _diagnostics: Diagnostics,
) -> io::Result<(Worker, Initial)> {
    let initial = read_windows_appearance();
    if previous != Some(initial) {
        write_cache(&path, initial);
    }

    let stop = Arc::new(AtomicBool::new(false));
    let stop_event_raw = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if stop_event_raw.is_null() {
        return Ok((
            Worker {
                stop,
                stop_event: SendHandle(0),
                thread: None,
            },
            Initial(Some(initial)),
        ));
    }

    let stop_bg = stop.clone();
    let stop_event_worker = SendHandle::from_handle(stop_event_raw);
    let thread = std::thread::Builder::new()
        .name("flea-win-appearance".into())
        .spawn(move || {
            let personalize_w =
                to_wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
            let mut hkey: HKEY = std::ptr::null_mut();
            if unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    personalize_w.as_ptr(),
                    0,
                    KEY_NOTIFY,
                    &mut hkey,
                )
            } != 0
            {
                return;
            }
            let notify_ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
            if notify_ev.is_null() {
                unsafe { RegCloseKey(hkey) };
                return;
            }
            let mut last = initial;
            let handles = [stop_event_worker.raw(), notify_ev];
            while !stop_bg.load(Ordering::Acquire) {
                unsafe { ResetEvent(notify_ev) };
                let rc = unsafe {
                    RegNotifyChangeKeyValue(hkey, 0, REG_NOTIFY_CHANGE_LAST_SET, notify_ev, 1)
                };
                if rc != 0 {
                    break;
                }
                let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                if stop_bg.load(Ordering::Acquire) || wait == WAIT_OBJECT_0 {
                    break;
                }
                if wait != WAIT_OBJECT_0 + 1 {
                    break;
                }
                let current = read_windows_appearance();
                if current != last {
                    last = current;
                    write_cache(&path, current);
                    if sender.send_blocking(Signal::Portal(current)).is_err() {
                        break;
                    }
                }
            }
            unsafe {
                CloseHandle(notify_ev);
                RegCloseKey(hkey);
            }
        })
        .ok();

    Ok((
        Worker {
            stop,
            stop_event: SendHandle::from_handle(stop_event_raw),
            thread,
        },
        Initial(Some(initial)),
    ))
}
