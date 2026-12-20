use super::super::{load_sym, open_lib};
use std::ffi::{c_int, c_long, c_uint, c_ulong, c_void};

pub(super) type Library = *mut c_void;
pub(super) type Face = *mut FaceRec;

#[repr(C)]
pub(super) struct FaceRec {
    longs: [c_long; 5],
    names: [*mut c_void; 2],
    fixed_sizes: c_int,
    sizes: *mut c_void,
    num_charmaps: c_int,
    charmaps: *mut c_void,
    generic: Generic,
    bbox: [c_long; 4],
    shorts: [i16; 8],
    pub(super) glyph: *mut GlyphSlot,
}

#[repr(C)]
struct Generic {
    data: *mut c_void,
    finalizer: Option<unsafe extern "C" fn(*mut c_void)>,
}

#[repr(C)]
pub(super) struct GlyphSlot {
    library: Library,
    face: Face,
    next: *mut GlyphSlot,
    glyph_index: c_uint,
    generic: Generic,
    metrics: [c_long; 8],
    linear_advances: [c_long; 2],
    pub(super) advance: [c_long; 2],
    format: c_uint,
    pub(super) bitmap: Bitmap,
    pub(super) left: c_int,
    pub(super) top: c_int,
}

#[repr(C)]
pub(super) struct Bitmap {
    pub(super) rows: c_uint,
    pub(super) width: c_uint,
    pub(super) pitch: c_int,
    pub(super) buffer: *mut u8,
    pub(super) num_grays: u16,
    pub(super) pixel_mode: u8,
    palette_mode: u8,
    palette: *mut c_void,
}

type Init = unsafe extern "C" fn(*mut Library) -> c_int;
type Done = unsafe extern "C" fn(Library) -> c_int;
type NewFace = unsafe extern "C" fn(Library, *const u8, c_long, c_long, *mut Face) -> c_int;
type DoneFace = unsafe extern "C" fn(Face) -> c_int;
type SetPixels = unsafe extern "C" fn(Face, c_uint, c_uint) -> c_int;
type CharIndex = unsafe extern "C" fn(Face, c_ulong) -> c_uint;
type FirstChar = unsafe extern "C" fn(Face, *mut c_uint) -> c_ulong;
type NextChar = unsafe extern "C" fn(Face, c_ulong, *mut c_uint) -> c_ulong;
type LoadGlyph = unsafe extern "C" fn(Face, c_uint, i32) -> c_int;

#[derive(Clone, Copy)]
pub(in crate::backend::imgthumb) struct FreeTypeLib {
    pub(super) init: Init,
    pub(super) done: Done,
    pub(super) new_face: NewFace,
    pub(super) done_face: DoneFace,
    pub(super) set_pixels: SetPixels,
    pub(super) char_index: CharIndex,
    pub(super) first_char: FirstChar,
    pub(super) next_char: NextChar,
    pub(super) load_glyph: LoadGlyph,
}

pub(super) const SONAME: &std::ffi::CStr = c"libfreetype.so.6";

impl FreeTypeLib {
    pub(in crate::backend::imgthumb) fn load() -> Option<Self> {
        let lib = open_lib(SONAME)?;
        macro_rules! symbol {
            ($name:literal, $signature:ty) => {{
                let pointer = load_sym(lib, $name)?;
                // SAFETY: each name below uses its signature from the FreeType C ABI.
                unsafe { std::mem::transmute::<*mut c_void, $signature>(pointer) }
            }};
        }
        Some(Self {
            init: symbol!(c"FT_Init_FreeType", Init),
            done: symbol!(c"FT_Done_FreeType", Done),
            new_face: symbol!(c"FT_New_Memory_Face", NewFace),
            done_face: symbol!(c"FT_Done_Face", DoneFace),
            set_pixels: symbol!(c"FT_Set_Pixel_Sizes", SetPixels),
            char_index: symbol!(c"FT_Get_Char_Index", CharIndex),
            first_char: symbol!(c"FT_Get_First_Char", FirstChar),
            next_char: symbol!(c"FT_Get_Next_Char", NextChar),
            load_glyph: symbol!(c"FT_Load_Glyph", LoadGlyph),
        })
    }
}
