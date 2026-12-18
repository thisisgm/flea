// Zero-dependency dlopen fallback for libjpeg.so.62 (libjpeg62-turbo ABI 62) when libturbojpeg.so.0 is absent.
use super::exif::JPEG_SOI;
use super::scale::fit_box;
use super::turbo::pick_scaling;
use super::{checked_pixel_len, dims_allowed, load_sym, open_lib, DecodedImage};
use flea::forkjail::CHILD_REFUSED;
use std::ffi::{c_void, CStr};
use std::os::raw::{c_int, c_ulong};

pub(crate) const SONAME: &CStr = c"libjpeg.so.62";

const JPEG_LIB_VERSION: c_int = 62;
const DECOMPRESS_SIZE: usize = 632;
const ERROR_MGR_SIZE: usize = 168;

const OFF_ERR: usize = 0;
const OFF_IMAGE_WIDTH: usize = 48;
const OFF_IMAGE_HEIGHT: usize = 52;
const OFF_JPEG_COLOR_SPACE: usize = 60;
const OFF_OUT_COLOR_SPACE: usize = 64;
const OFF_SCALE_NUM: usize = 68;
const OFF_SCALE_DENOM: usize = 72;
const OFF_OUTPUT_WIDTH: usize = 136;
const OFF_OUTPUT_HEIGHT: usize = 140;
const OFF_OUTPUT_COMPONENTS: usize = 148;
const OFF_OUTPUT_SCANLINE: usize = 168;
const OFF_ERROR_EXIT: usize = 0;
const OFF_OUTPUT_MESSAGE: usize = 16;

const JCS_RGB: c_int = 2;
const JCS_CMYK: c_int = 4;
const JCS_YCCK: c_int = 5;
const JPEG_HEADER_OK: c_int = 1;

const DCT_EIGHTHS: [(u32, u32); 8] = [
    (1, 8),
    (1, 4),
    (3, 8),
    (1, 2),
    (5, 8),
    (3, 4),
    (7, 8),
    (1, 1),
];

#[repr(C, align(8))]
struct RawDecompress([u8; DECOMPRESS_SIZE]);

#[repr(C, align(8))]
struct RawErrorMgr([u8; ERROR_MGR_SIZE]);

type StdError = unsafe extern "C" fn(*mut RawErrorMgr) -> *mut RawErrorMgr;
type CreateDecompress = unsafe extern "C" fn(*mut RawDecompress, c_int, usize);
type DestroyDecompress = unsafe extern "C" fn(*mut RawDecompress);
type MemSrc = unsafe extern "C" fn(*mut RawDecompress, *const u8, c_ulong);
type ReadHeader = unsafe extern "C" fn(*mut RawDecompress, c_int) -> c_int;
type CalcDims = unsafe extern "C" fn(*mut RawDecompress);
type StartDecompress = unsafe extern "C" fn(*mut RawDecompress) -> c_int;
type ReadScanlines = unsafe extern "C" fn(*mut RawDecompress, *mut *mut u8, u32) -> u32;
type FinishDecompress = unsafe extern "C" fn(*mut RawDecompress) -> c_int;

unsafe extern "C" {
    fn _exit(code: c_int) -> !;
}

extern "C" fn refuse_on_error(_cinfo: *mut c_void) -> ! {
    // SAFETY: invoked only on fatal libjpeg error inside a forked job child; exits with CHILD_REFUSED.
    unsafe { _exit(CHILD_REFUSED) }
}

extern "C" fn silent_message(_cinfo: *mut c_void) {}

struct ErrorMgrGuard(*mut RawErrorMgr);

impl Drop for ErrorMgrGuard {
    fn drop(&mut self) {
        // SAFETY: self.0 came from Box::into_raw and is dropped after DecompressGuard finishes with it.
        unsafe { drop(Box::from_raw(self.0)) };
    }
}

struct DecompressGuard {
    cinfo: Box<RawDecompress>,
    destroy: DestroyDecompress,
}

impl Drop for DecompressGuard {
    fn drop(&mut self) {
        // SAFETY: self.cinfo was initialized by jpeg_CreateDecompress and is destroyed once.
        unsafe { (self.destroy)(&mut *self.cinfo) };
    }
}

#[derive(Clone, Copy)]
pub(crate) struct JpegLib {
    std_error: StdError,
    create: CreateDecompress,
    destroy: DestroyDecompress,
    mem_src: MemSrc,
    read_header: ReadHeader,
    calc_dims: CalcDims,
    start: StartDecompress,
    read_scanlines: ReadScanlines,
    finish: FinishDecompress,
}

fn read_u32(buf: &[u8], off: usize) -> u32 {
    u32::from_ne_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn read_i32(buf: &[u8], off: usize) -> i32 {
    i32::from_ne_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn write_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_ne_bytes());
}

fn write_i32(buf: &mut [u8], off: usize, v: i32) {
    buf[off..off + 4].copy_from_slice(&v.to_ne_bytes());
}

fn write_usize(buf: &mut [u8], off: usize, v: usize) {
    buf[off..off + 8].copy_from_slice(&v.to_ne_bytes());
}

impl JpegLib {
    pub(crate) fn load(soname: &CStr) -> Option<Self> {
        if std::mem::size_of::<usize>() != 8 {
            return None;
        }
        let lib = open_lib(soname)?;
        let std_error_p = load_sym(lib, c"jpeg_std_error")?;
        let create_p = load_sym(lib, c"jpeg_CreateDecompress")?;
        let destroy_p = load_sym(lib, c"jpeg_destroy_decompress")?;
        let mem_src_p = load_sym(lib, c"jpeg_mem_src")?;
        let read_header_p = load_sym(lib, c"jpeg_read_header")?;
        let calc_dims_p = load_sym(lib, c"jpeg_calc_output_dimensions")?;
        let start_p = load_sym(lib, c"jpeg_start_decompress")?;
        let read_scanlines_p = load_sym(lib, c"jpeg_read_scanlines")?;
        let finish_p = load_sym(lib, c"jpeg_finish_decompress")?;
        // SAFETY: each symbol comes from libjpeg.so.62 and matches jpeglib.h ABI 62 prototypes.
        unsafe {
            Some(Self {
                std_error: std::mem::transmute::<*mut c_void, StdError>(std_error_p),
                create: std::mem::transmute::<*mut c_void, CreateDecompress>(create_p),
                destroy: std::mem::transmute::<*mut c_void, DestroyDecompress>(destroy_p),
                mem_src: std::mem::transmute::<*mut c_void, MemSrc>(mem_src_p),
                read_header: std::mem::transmute::<*mut c_void, ReadHeader>(read_header_p),
                calc_dims: std::mem::transmute::<*mut c_void, CalcDims>(calc_dims_p),
                start: std::mem::transmute::<*mut c_void, StartDecompress>(start_p),
                read_scanlines: std::mem::transmute::<*mut c_void, ReadScanlines>(read_scanlines_p),
                finish: std::mem::transmute::<*mut c_void, FinishDecompress>(finish_p),
            })
        }
    }

    /// Decodes a JPEG into RGB with hardware DCT scaling via libjpeg62-turbo ABI 62.
    pub(crate) fn decode(&self, bytes: &[u8], target_size: u32) -> Option<DecodedImage> {
        if bytes.len() < 4 || !bytes.starts_with(&JPEG_SOI) {
            return None;
        }
        let jerr = ErrorMgrGuard(Box::into_raw(Box::new(RawErrorMgr([0u8; ERROR_MGR_SIZE]))));
        // SAFETY: jerr.0 points to ERROR_MGR_SIZE aligned bytes matching struct jpeg_error_mgr.
        let err_ptr = unsafe { (self.std_error)(jerr.0) };
        if err_ptr.is_null() {
            return None;
        }
        // SAFETY: err_ptr is non-null and points to an initialized jpeg_error_mgr; writing through err_ptr preserves provenance.
        unsafe {
            err_ptr
                .cast::<u8>()
                .add(OFF_ERROR_EXIT)
                .cast::<usize>()
                .write_unaligned(refuse_on_error as *const () as usize);
            err_ptr
                .cast::<u8>()
                .add(OFF_OUTPUT_MESSAGE)
                .cast::<usize>()
                .write_unaligned(silent_message as *const () as usize);
        }
        let mut cinfo = Box::new(RawDecompress([0u8; DECOMPRESS_SIZE]));
        write_usize(&mut cinfo.0, OFF_ERR, err_ptr as usize);
        // SAFETY: cinfo has exact ABI 62 size and alignment; jerr outlives guard below.
        unsafe { (self.create)(&mut *cinfo, JPEG_LIB_VERSION, DECOMPRESS_SIZE) };
        let mut guard = DecompressGuard {
            cinfo,
            destroy: self.destroy,
        };
        // SAFETY: guard.cinfo is initialized and bytes remains alive through finish/drop.
        unsafe { (self.mem_src)(&mut *guard.cinfo, bytes.as_ptr(), bytes.len() as c_ulong) };
        // SAFETY: guard.cinfo has a valid memory source attached above.
        if unsafe { (self.read_header)(&mut *guard.cinfo, 1) } != JPEG_HEADER_OK {
            return None;
        }
        let sw = read_u32(&guard.cinfo.0, OFF_IMAGE_WIDTH);
        let sh = read_u32(&guard.cinfo.0, OFF_IMAGE_HEIGHT);
        let cs = read_i32(&guard.cinfo.0, OFF_JPEG_COLOR_SPACE);
        if cs == JCS_CMYK || cs == JCS_YCCK || !dims_allowed(sw, sh) {
            return None;
        }
        let (tw, th) = fit_box(sw, sh, target_size);
        let (num, denom) = pick_scaling(sw, sh, tw, th, &DCT_EIGHTHS);
        write_i32(&mut guard.cinfo.0, OFF_OUT_COLOR_SPACE, JCS_RGB);
        write_u32(&mut guard.cinfo.0, OFF_SCALE_NUM, num);
        write_u32(&mut guard.cinfo.0, OFF_SCALE_DENOM, denom);
        // SAFETY: guard.cinfo header is parsed and output color/scale parameters are valid.
        unsafe { (self.calc_dims)(&mut *guard.cinfo) };
        let dw = read_u32(&guard.cinfo.0, OFF_OUTPUT_WIDTH);
        let dh = read_u32(&guard.cinfo.0, OFF_OUTPUT_HEIGHT);
        let comps = read_i32(&guard.cinfo.0, OFF_OUTPUT_COMPONENTS);
        if comps != 3 || !dims_allowed(dw, dh) {
            return None;
        }
        let row_bytes = (dw as usize).checked_mul(3)?;
        let buf_len = checked_pixel_len(dw, dh, 3)?;
        let mut pixels = vec![0u8; buf_len];
        // SAFETY: guard.cinfo is ready to start decompression.
        if unsafe { (self.start)(&mut *guard.cinfo) } == 0 {
            return None;
        }
        while read_u32(&guard.cinfo.0, OFF_OUTPUT_SCANLINE) < dh {
            let line = read_u32(&guard.cinfo.0, OFF_OUTPUT_SCANLINE) as usize;
            let offset = line.checked_mul(row_bytes)?;
            let mut row_ptr = pixels.get_mut(offset..offset + row_bytes)?.as_mut_ptr();
            // SAFETY: row_ptr points to row_bytes writable bytes for one RGB scanline.
            let got = unsafe { (self.read_scanlines)(&mut *guard.cinfo, &mut row_ptr, 1) };
            if got == 0 {
                return None;
            }
        }
        // SAFETY: all output scanlines have been read before finishing decompression.
        let _ = unsafe { (self.finish)(&mut *guard.cinfo) };
        drop(guard);
        drop(jerr);
        Some(DecodedImage {
            pixels,
            width: dw,
            height: dh,
            source_width: sw,
            source_height: sh,
            channels: 3,
        })
    }
}
