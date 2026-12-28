//! Files on the clipboard, in the form Explorer reads and writes.
use super::paths::{from_wide, wide};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::Duration;
use windows_sys::Win32::Foundation::{GlobalFree, POINT};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::UI::Shell::{DragQueryFileW, DROPFILES};

const CF_HDROP: u32 = 15;
const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;
/// Another program may hold the clipboard for a moment.
const TRIES: u32 = 6;
const TRY_AGAIN: Duration = Duration::from_millis(8);

/// The clipboard, open until dropped.
pub struct Clipboard(());

impl Clipboard {
    pub fn open() -> Option<Self> {
        (0..TRIES).find_map(|at| {
            if at > 0 {
                std::thread::sleep(TRY_AGAIN);
            }
            (unsafe { OpenClipboard(std::ptr::null_mut()) } != 0).then_some(Self(()))
        })
    }

    /// Hands `bytes` over; the system owns them once it accepts.
    fn put(&self, format: u32, bytes: &[u8]) -> bool {
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            if memory.is_null() {
                return false;
            }
            let to = GlobalLock(memory).cast::<u8>();
            if !to.is_null() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
                GlobalUnlock(memory);
                if !SetClipboardData(format, memory).is_null() {
                    return true;
                }
            }
            GlobalFree(memory);
            false
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

fn effect_format() -> u32 {
    unsafe { RegisterClipboardFormatW(wide("Preferred DropEffect").as_ptr()) }
}

pub fn files() -> Option<(bool, Vec<PathBuf>)> {
    let _open = Clipboard::open()?;
    let drop = unsafe { GetClipboardData(CF_HDROP) };
    if drop.is_null() {
        return None;
    }
    let mut paths = Vec::new();
    unsafe {
        for at in 0..DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0) {
            let len = DragQueryFileW(drop, at, std::ptr::null_mut(), 0);
            let mut name = vec![0u16; len as usize + 1];
            DragQueryFileW(drop, at, name.as_mut_ptr(), len + 1);
            paths.push(PathBuf::from(from_wide(&name)));
        }
    }
    let mut cut = false;
    unsafe {
        let effect = GetClipboardData(effect_format());
        let at = if effect.is_null() {
            std::ptr::null_mut()
        } else {
            GlobalLock(effect)
        };
        if !at.is_null() {
            cut = at.cast::<u32>().read_unaligned() & DROPEFFECT_MOVE != 0;
            GlobalUnlock(effect);
        }
    }
    Some((cut, paths))
}

pub fn set_files(cut: bool, paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("no valid paths for clipboard".into());
    }
    let head = DROPFILES {
        pFiles: std::mem::size_of::<DROPFILES>() as u32,
        pt: POINT { x: 0, y: 0 },
        fNC: 0,
        fWide: 1,
    };
    let head: [u8; std::mem::size_of::<DROPFILES>()] = unsafe { std::mem::transmute(head) };
    let mut bytes = head.to_vec();
    let names = paths
        .iter()
        .flat_map(|path| path.as_os_str().encode_wide().chain([0]))
        .chain([0]);
    bytes.extend(names.flat_map(u16::to_le_bytes));
    let open = Clipboard::open().ok_or("another program is using the clipboard")?;
    unsafe { EmptyClipboard() };
    if !open.put(CF_HDROP, &bytes) {
        return Err("the clipboard refused the files".into());
    }
    let effect = if cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY
    };
    open.put(effect_format(), &effect.to_le_bytes());
    Ok(())
}

pub fn clear() {
    if let Some(_open) = Clipboard::open() {
        unsafe { EmptyClipboard() };
    }
}
