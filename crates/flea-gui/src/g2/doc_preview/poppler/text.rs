use super::{symbol, Page};
use std::ffi::{c_char, c_int, c_void};

unsafe extern "C" {
    fn strnlen(text: *const c_char, max: usize) -> usize;
}

pub const MAX_TEXT: usize = 1024 * 1024;
pub const MAX_RECTS: usize = 64 * 1024;

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Rectangle {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

pub struct PageText {
    pub text: String,
    pub points: (f64, f64),
    pub boxes: Vec<Rectangle>,
}

pub enum ExtractedText {
    Text(PageText),
    Empty,
    OverLimit,
    Failed,
}

type GetText = unsafe extern "C" fn(*mut c_void) -> *mut c_char;
type GetLayout = unsafe extern "C" fn(*mut c_void, *mut *mut Rectangle, *mut u32) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void);

pub(super) struct Api {
    text: GetText,
    layout: GetLayout,
    free: Free,
}

struct Owned<T>(*mut T, Free);

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        // SAFETY: Only nullable allocations returned by these GLib APIs are wrapped.
        unsafe { (self.1)(self.0.cast()) }
    }
}

impl Api {
    pub(super) unsafe fn load(poppler: *mut c_void, glib: *mut c_void) -> Option<Self> {
        // SAFETY: poppler and glib are live dlopen handles and each symbol matches its documented C signature.
        unsafe {
            Some(Self {
                text: symbol(poppler, c"poppler_page_get_text").ok()?,
                layout: symbol(poppler, c"poppler_page_get_text_layout").ok()?,
                free: symbol(glib, c"g_free").ok()?,
            })
        }
    }

    pub(super) fn extract(&self, page: &Page<'_>) -> ExtractedText {
        let points = page.size();
        if ![points.0, points.1]
            .into_iter()
            .all(|n| n.is_finite() && n > 0.)
        {
            return ExtractedText::Failed;
        }
        // SAFETY: Poppler owns the live page and returns a nullable, NUL-terminated GLib allocation.
        let text = Owned(unsafe { (self.text)(page.raw) }, self.free);
        if text.0.is_null() {
            return ExtractedText::Failed;
        }
        // SAFETY: The live allocation is NUL-terminated and strnlen scans at most the byte cap plus one.
        let len = unsafe { strnlen(text.0, MAX_TEXT + 1) };
        if len == 0 {
            return ExtractedText::Empty;
        }
        if len > MAX_TEXT {
            return ExtractedText::OverLimit;
        }
        // SAFETY: strnlen measured len bytes in the allocation that text still owns.
        let bytes = unsafe { std::slice::from_raw_parts(text.0.cast::<u8>(), len) };
        let Ok(value) = std::str::from_utf8(bytes) else {
            return ExtractedText::Failed;
        };
        let (mut rects, mut count) = (std::ptr::null_mut(), 0);
        // SAFETY: The page is live and both output pointers have their documented C types.
        let ok = unsafe { (self.layout)(page.raw, &mut rects, &mut count) };
        let rects = Owned(rects, self.free);
        let count = count as usize;
        let valid = ok != 0
            && !rects.0.is_null()
            && rects.0.is_aligned()
            && count <= MAX_RECTS
            && count == value.chars().count();
        // SAFETY: On success Poppler returns count initialized PopplerRectangle values in this allocation.
        let boxes = if valid {
            unsafe { std::slice::from_raw_parts(rects.0, count) }.to_vec()
        } else {
            Vec::new()
        };
        ExtractedText::Text(PageText {
            text: value.to_owned(),
            points,
            boxes,
        })
    }
}
