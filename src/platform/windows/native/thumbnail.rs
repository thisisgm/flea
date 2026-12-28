//! Explorer's own thumbnails, for every type it has a provider for, read back as plain pixels.
use super::paths::wide;
use crate::native::platform::Bitmap;
use std::path::Path;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::UI::Shell::{
    SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY,
};

const MAX_EDGE: i32 = 4096;

// IID_IShellItemImageFactory = {bcc18b79-ba16-442f-80c4-8a59c30c463b}
const IID_ISHELL_ITEM_IMAGE_FACTORY: GUID = GUID {
    data1: 0xbcc1_8b79,
    data2: 0xba16,
    data3: 0x442f,
    data4: [0x80, 0xc4, 0x8a, 0x59, 0xc3, 0x0c, 0x46, 0x3b],
};

#[repr(C)]
struct IShellItemImageFactoryVtbl {
    query_interface: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *const GUID,
        *mut *mut core::ffi::c_void,
    ) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32,
    release: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32,
    get_image:
        unsafe extern "system" fn(*mut core::ffi::c_void, SIZE, i32, *mut HBITMAP) -> HRESULT,
}

#[repr(C)]
struct IShellItemImageFactory {
    vtbl: *const IShellItemImageFactoryVtbl,
}

/// A drawing thread's COM apartment and the memory device its bitmaps are read through.
pub struct Apartment {
    entered: bool,
    device: HDC,
}

impl Apartment {
    pub fn enter() -> Self {
        let mode = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
        Self {
            entered: unsafe { CoInitializeEx(std::ptr::null(), mode) } >= 0,
            device: unsafe { CreateCompatibleDC(std::ptr::null_mut()) },
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { DeleteDC(self.device) };
        if self.entered {
            unsafe { CoUninitialize() };
        }
    }
}

struct Handle(HBITMAP);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0.cast()) };
    }
}

pub fn draw(thread: &Apartment, path: &Path, edge: u32) -> Option<Bitmap> {
    if !thread.entered || thread.device.is_null() {
        return None;
    }
    let mut factory: *mut core::ffi::c_void = std::ptr::null_mut();
    let made = unsafe {
        SHCreateItemFromParsingName(
            wide(path).as_ptr(),
            std::ptr::null_mut(),
            &IID_ISHELL_ITEM_IMAGE_FACTORY,
            &mut factory,
        )
    };
    if made < 0 || factory.is_null() {
        return None;
    }
    let mut bitmap: HBITMAP = std::ptr::null_mut();
    let size = SIZE {
        cx: edge as i32,
        cy: edge as i32,
    };
    let flags = SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT | SIIGBF_BIGGERSIZEOK;
    let drawn = unsafe {
        let vtbl = &*(*factory.cast::<IShellItemImageFactory>()).vtbl;
        let drawn = (vtbl.get_image)(factory, size, flags, &mut bitmap);
        (vtbl.release)(factory);
        drawn
    };
    if bitmap.is_null() {
        return None;
    }
    let bitmap = Handle(bitmap);
    if drawn < 0 {
        None
    } else {
        pixels(thread.device, &bitmap)
    }
}

fn pixels(device: HDC, bitmap: &Handle) -> Option<Bitmap> {
    let mut shape: BITMAP = unsafe { std::mem::zeroed() };
    let bytes = std::mem::size_of::<BITMAP>() as i32;
    unsafe { GetObjectW(bitmap.0.cast(), bytes, (&raw mut shape).cast()) };
    let (width, height) = (shape.bmWidth, shape.bmHeight);
    if !(1..=MAX_EDGE).contains(&width) || !(1..=MAX_EDGE).contains(&height) {
        return None;
    }
    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = width;
    // Negative asks for the top row first.
    info.bmiHeader.biHeight = -height;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    let (width, height) = (width as u32, height as u32);
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    let into = rgba.as_mut_ptr().cast();
    if unsafe { GetDIBits(device, bitmap.0, 0, height, into, &mut info, DIB_RGB_COLORS) } <= 0 {
        return None;
    }
    // BGRA to RGBA. Many providers leave alpha at zero throughout, which means opaque.
    let mut alpha = 0u8;
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        alpha |= pixel[3];
    }
    if alpha == 0 {
        rgba.chunks_exact_mut(4).for_each(|pixel| pixel[3] = 255);
    }
    Some(Bitmap {
        width,
        height,
        rgba,
    })
}
