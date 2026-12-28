//! Event-driven Windows Recycle Bin monitor using `SHQueryRecycleBinW` + `FindFirstChangeNotificationW`
//! on mounted fixed drives' `$Recycle.Bin` folders (0% idle CPU, zero polling wakeups).

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
    GetDriveTypeW, GetLogicalDrives, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE,
};

#[repr(C)]
struct ShQueryRbInfo {
    cb_size: u32,
    i64_size: i64,
    i64_num_items: i64,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHQueryRecycleBinW(psz_root_path: *const u16, p_sh_query_rb_info: *mut ShQueryRbInfo)
        -> i32;
}

fn query_recycle_bin_count() -> u64 {
    let mut info = ShQueryRbInfo {
        cb_size: std::mem::size_of::<ShQueryRbInfo>() as u32,
        i64_size: 0,
        i64_num_items: 0,
    };
    let hr = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) };
    if hr == 0 && info.i64_num_items >= 0 {
        info.i64_num_items as u64
    } else {
        0
    }
}

struct StopInner {
    flag: AtomicBool,
    event: usize,
}

impl Drop for StopInner {
    fn drop(&mut self) {
        let h = self.event as HANDLE;
        if !h.is_null() {
            unsafe { CloseHandle(h) };
        }
    }
}

#[derive(Clone)]
pub struct Stop(Arc<StopInner>);

impl Default for Stop {
    fn default() -> Self {
        Self::new().unwrap_or_else(|_| {
            Self(Arc::new(StopInner {
                flag: AtomicBool::new(false),
                event: 0,
            }))
        })
    }
}

impl Stop {
    pub fn new() -> io::Result<Self> {
        let ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        Ok(Self(Arc::new(StopInner {
            flag: AtomicBool::new(false),
            event: ev as usize,
        })))
    }
    pub fn wake(&self) {
        self.0.flag.store(true, Ordering::SeqCst);
        let h = self.0.event as HANDLE;
        if !h.is_null() {
            unsafe { SetEvent(h) };
        }
    }
    pub fn is_stopped(&self) -> bool {
        self.0.flag.load(Ordering::SeqCst)
    }
    fn event_handle(&self) -> HANDLE {
        self.0.event as HANDLE
    }
}

pub enum Next {
    Count(u64),
    Handover,
    Stopped,
}

pub struct Watch {
    stop: Stop,
    last_count: u64,
    handles: Vec<usize>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        for h in self.handles.drain(..) {
            unsafe { FindCloseChangeNotification(h as HANDLE) };
        }
    }
}

fn open_recycle_bin_watches() -> Vec<usize> {
    const DRIVE_FIXED: u32 = 3;
    let flags =
        FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root_w: Vec<u16> = OsStr::new(&format!("{letter}:\\"))
            .encode_wide()
            .chain(Some(0))
            .collect();
        if unsafe { GetDriveTypeW(root_w.as_ptr()) } != DRIVE_FIXED {
            continue;
        }
        let rb = PathBuf::from(format!("{letter}:\\$Recycle.Bin"));
        if !rb.is_dir() {
            continue;
        }
        let rb_w: Vec<u16> = OsStr::new(&rb).encode_wide().chain(Some(0)).collect();
        let h = unsafe { FindFirstChangeNotificationW(rb_w.as_ptr(), 1, flags) };
        if h != INVALID_HANDLE_VALUE && !h.is_null() {
            out.push(h as usize);
        }
    }
    out
}

impl Watch {
    pub fn open(_home: PathBuf, _mounts: File) -> io::Result<(Self, Stop, u64)> {
        let stop = Stop::new()?;
        let (watch, count) = Self::open_stoppable(_home, _mounts, stop.clone())?;
        Ok((watch, stop, count))
    }

    pub fn open_stoppable(_home: PathBuf, _mounts: File, stop: Stop) -> io::Result<(Self, u64)> {
        let count = query_recycle_bin_count();
        let handles = open_recycle_bin_watches();
        Ok((
            Self {
                stop,
                last_count: count,
                handles,
            },
            count,
        ))
    }

    pub fn next_count(&mut self) -> io::Result<Next> {
        let stop_ev = self.stop.event_handle();
        let mut wait_handles: Vec<HANDLE> = Vec::with_capacity(1 + self.handles.len());
        if !stop_ev.is_null() {
            wait_handles.push(stop_ev);
        }
        let first_dir = wait_handles.len();
        for &h in &self.handles {
            wait_handles.push(h as HANDLE);
        }

        while !self.stop.is_stopped() {
            let timeout = if !self.handles.is_empty() {
                INFINITE
            } else {
                5_000
            };
            let wait = if wait_handles.is_empty() {
                std::thread::sleep(std::time::Duration::from_secs(5));
                continue;
            } else {
                unsafe {
                    WaitForMultipleObjects(
                        wait_handles.len() as u32,
                        wait_handles.as_ptr(),
                        0,
                        timeout,
                    )
                }
            };
            if self.stop.is_stopped() || (!stop_ev.is_null() && wait == WAIT_OBJECT_0) {
                return Ok(Next::Stopped);
            }
            if wait >= WAIT_OBJECT_0 + first_dir as u32
                && wait < WAIT_OBJECT_0 + wait_handles.len() as u32
            {
                let idx = (wait - WAIT_OBJECT_0) as usize;
                unsafe { FindNextChangeNotification(wait_handles[idx]) };
            }
            let count = query_recycle_bin_count();
            if count != self.last_count {
                self.last_count = count;
                return Ok(Next::Count(count));
            }
        }
        Ok(Next::Stopped)
    }
}
