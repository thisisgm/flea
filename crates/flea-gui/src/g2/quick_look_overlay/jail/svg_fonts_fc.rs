//! Single-pass `libfontconfig.so.1` lookup shared between sans-serif and monospace SVG fallback faces.
#[cfg(test)]
use super::{bundled_fallback, ResolvedFallbacks};
use super::{is_symbol_name, read_aliased_font};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;
const FC_MATCH_PATTERN: c_int = 0;
const FC_RESULT_MATCH: c_int = 0;

#[repr(C)]
struct FcFontSet {
    nfont: c_int,
    sfont: c_int,
    fonts: *mut *mut c_void,
}

// SAFETY: POSIX `dlfcn.h` dynamic loader symbols from libc/libdl with exact C ABI signatures.
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

/// Resolves a `dlsym` function symbol into type `T`.
///
/// # Safety
/// - `handle` must be a live handle returned by `dlopen`.
/// - `name` must be a valid NUL-terminated symbol name in `handle`.
/// - `T` must be a C ABI function pointer type whose exact signature matches the resolved symbol
///   and whose size equals `size_of::<*mut c_void>()`.
unsafe fn load_sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
    const {
        assert!(std::mem::size_of::<T>() == std::mem::size_of::<*mut c_void>());
    }
    // SAFETY: Caller guarantees `handle` is live and `name` is NUL-terminated.
    let ptr = unsafe { dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    // SAFETY: `ptr` is non-null, POSIX guarantees `dlsym` returns an address convertible to the
    // matching C ABI function pointer `T`, and caller guarantees `T` matches the symbol signature.
    Some(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&ptr) })
}

struct FcApi {
    handle: *mut c_void,
    init_load: unsafe extern "C" fn() -> *mut c_void,
    #[cfg(test)]
    config_create: unsafe extern "C" fn() -> *mut c_void,
    #[cfg(test)]
    app_font_add_file: unsafe extern "C" fn(*mut c_void, *const u8) -> c_int,
    #[cfg(test)]
    build_fonts: unsafe extern "C" fn(*mut c_void) -> c_int,
    config_destroy: unsafe extern "C" fn(*mut c_void),
    name_parse: unsafe extern "C" fn(*const u8) -> *mut c_void,
    config_sub: unsafe extern "C" fn(*mut c_void, *mut c_void, c_int) -> c_int,
    default_sub: unsafe extern "C" fn(*mut c_void),
    font_sort: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        c_int,
        *mut *mut c_void,
        *mut c_int,
    ) -> *mut FcFontSet,
    get_str: unsafe extern "C" fn(*const c_void, *const c_char, c_int, *mut *const c_char) -> c_int,
    get_int: unsafe extern "C" fn(*const c_void, *const c_char, c_int, *mut c_int) -> c_int,
    pat_destroy: unsafe extern "C" fn(*mut c_void),
    set_destroy: unsafe extern "C" fn(*mut FcFontSet),
}

impl Drop for FcApi {
    fn drop(&mut self) {
        // SAFETY: `self.handle` is a live `dlopen` handle uniquely owned by `FcApi`; no Fontconfig
        // objects or function pointers outlive `self`, and `dlclose` runs exactly once here.
        unsafe { dlclose(self.handle) };
    }
}

impl FcApi {
    fn open() -> Option<Self> {
        // SAFETY: Static NUL-terminated soname and valid POSIX `RTLD_*` flags; null return is checked.
        let handle = unsafe { dlopen(c"libfontconfig.so.1".as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if handle.is_null() {
            return None;
        }
        // SAFETY: `handle` is a live non-null `libfontconfig.so.1` handle and every symbol name
        // and `unsafe extern "C" fn` type matches `fontconfig/fontconfig.h`.
        let load = || unsafe {
            Some(Self {
                handle,
                init_load: load_sym(handle, c"FcInitLoadConfigAndFonts")?,
                #[cfg(test)]
                config_create: load_sym(handle, c"FcConfigCreate")?,
                #[cfg(test)]
                app_font_add_file: load_sym(handle, c"FcConfigAppFontAddFile")?,
                #[cfg(test)]
                build_fonts: load_sym(handle, c"FcConfigBuildFonts")?,
                config_destroy: load_sym(handle, c"FcConfigDestroy")?,
                name_parse: load_sym(handle, c"FcNameParse")?,
                config_sub: load_sym(handle, c"FcConfigSubstitute")?,
                default_sub: load_sym(handle, c"FcDefaultSubstitute")?,
                font_sort: load_sym(handle, c"FcFontSort")?,
                get_str: load_sym(handle, c"FcPatternGetString")?,
                get_int: load_sym(handle, c"FcPatternGetInteger")?,
                pat_destroy: load_sym(handle, c"FcPatternDestroy")?,
                set_destroy: load_sym(handle, c"FcFontSetDestroy")?,
            })
        };
        let api = load();
        if api.is_none() {
            // SAFETY: `handle` is live, was not transferred into `FcApi`, and is closed once here.
            unsafe { dlclose(handle) };
        }
        api
    }

    fn pick_from_config(
        &self,
        config: *mut c_void,
        generic: &str,
        require_mono: bool,
        family: &str,
        postscript: &str,
    ) -> Option<Vec<u8>> {
        let query = CString::new(format!("{generic}:lang=en:scalable=true")).ok()?;
        // SAFETY: `query` is a live NUL-terminated `FcChar8*`; null return is checked and non-null
        // `pattern` is owned by this scope until `pat_destroy`.
        let pattern = unsafe { (self.name_parse)(query.as_bytes_with_nul().as_ptr()) };
        if pattern.is_null() {
            return None;
        }
        let mut found = None;
        // SAFETY: `config` is a live `FcConfig*` owned by the caller, `pattern` is a live non-null
        // `FcPattern*`, and `FC_MATCH_PATTERN` is a valid `FcMatchKind`.
        if unsafe { (self.config_sub)(config, pattern, FC_MATCH_PATTERN) } != 0 {
            // SAFETY: `pattern` is a live non-null `FcPattern*`.
            unsafe { (self.default_sub)(pattern) };
            let mut status = 1;
            // SAFETY: `config` and `pattern` are live Fontconfig handles, `csp` may be NULL, and
            // `&mut status` is a valid out-pointer; non-null `set` is destroyed before return.
            let set =
                unsafe { (self.font_sort)(config, pattern, 0, std::ptr::null_mut(), &mut status) };
            if !set.is_null() {
                // SAFETY: `set` is a live non-null `FcFontSet*` owned by this scope until
                // `set_destroy`. When `nfont > 0` and `fonts` is non-null, Fontconfig guarantees
                // `fonts[0..nfont]` are valid `FcPattern*` slots for the lifetime of `set`.
                let faces = unsafe {
                    let count = (*set).nfont.max(0) as usize;
                    if count == 0 || (*set).fonts.is_null() {
                        &[][..]
                    } else {
                        std::slice::from_raw_parts((*set).fonts, count)
                    }
                };
                for &face in faces {
                    if face.is_null() {
                        continue;
                    }
                    let mut fam_ptr: *const c_char = std::ptr::null();
                    // SAFETY: `face` is a non-null `FcPattern*` borrowed from `set`, `c"family"` is
                    // NUL-terminated, and `&mut fam_ptr` is a valid out-pointer.
                    let got_family =
                        unsafe { (self.get_str)(face, c"family".as_ptr(), 0, &mut fam_ptr) };
                    if got_family == FC_RESULT_MATCH && !fam_ptr.is_null() {
                        // SAFETY: `FcPatternGetString` succeeded with non-null `fam_ptr`, which is
                        // a NUL-terminated string owned by `set` and valid until `set_destroy`.
                        if let Ok(fam) = unsafe { CStr::from_ptr(fam_ptr) }.to_str()
                            && is_symbol_name(fam)
                        {
                            continue;
                        }
                    }
                    let mut file_ptr: *const c_char = std::ptr::null();
                    // SAFETY: `face` is a non-null `FcPattern*` borrowed from `set`, `c"file"` is
                    // NUL-terminated, and `&mut file_ptr` is a valid out-pointer.
                    let got_file =
                        unsafe { (self.get_str)(face, c"file".as_ptr(), 0, &mut file_ptr) };
                    if got_file != FC_RESULT_MATCH || file_ptr.is_null() {
                        continue;
                    }
                    // SAFETY: `FcPatternGetString` succeeded with non-null `file_ptr`, which is a
                    // NUL-terminated string owned by `set` and valid until `set_destroy`.
                    let Ok(file) = unsafe { CStr::from_ptr(file_ptr) }.to_str() else {
                        continue;
                    };
                    if is_symbol_name(file) {
                        continue;
                    }
                    let mut face_index = 0;
                    // SAFETY: `face` is a non-null `FcPattern*` borrowed from `set`, `c"index"` is
                    // NUL-terminated, and `&mut face_index` is a valid out-pointer.
                    let _ = unsafe { (self.get_int)(face, c"index".as_ptr(), 0, &mut face_index) };
                    let Ok(fc_index) = u32::try_from(face_index) else {
                        continue;
                    };
                    if let Some(bytes) = read_aliased_font(
                        Path::new(file),
                        fc_index,
                        require_mono,
                        family,
                        postscript,
                    ) {
                        found = Some(bytes);
                        break;
                    }
                }
                // SAFETY: `set` is a live non-null `FcFontSet*` owned by this scope; all borrowed
                // pattern pointers and C strings have ended, and `set` is destroyed once here.
                unsafe { (self.set_destroy)(set) };
            }
        }
        // SAFETY: `pattern` is a live non-null `FcPattern*` owned by this scope and destroyed once.
        unsafe { (self.pat_destroy)(pattern) };
        found
    }
}

/// Resolves both sans-serif and monospace candidates from a single loaded `FcConfig`.
pub(super) fn resolve_via_fontconfig_default() -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let Some(fc) = FcApi::open() else {
        return (None, None);
    };
    // SAFETY: `fc` holds a live `libfontconfig.so.1` handle and valid `FcInitLoadConfigAndFonts`
    // symbol; null return is checked and non-null `config` is destroyed before return.
    let config = unsafe { (fc.init_load)() };
    if config.is_null() {
        return (None, None);
    }
    let sans = fc.pick_from_config(
        config,
        "sans-serif",
        false,
        "IBM Plex Sans",
        "IBMPlexSans-Regular",
    );
    let mono = fc.pick_from_config(config, "monospace", true, "Lilex", "Lilex-Regular");
    // SAFETY: `config` is a live non-null `FcConfig*` owned by this scope and destroyed once after
    // both `pick_from_config` calls have released all borrowed references.
    unsafe { (fc.config_destroy)(config) };
    (sans, mono)
}

#[cfg(test)]
pub(in super::super) fn resolve_with_private_fc(font_paths: &[&Path]) -> (ResolvedFallbacks, bool) {
    let Some(fc) = FcApi::open() else {
        return (
            ResolvedFallbacks {
                sans: bundled_fallback("IBM Plex Sans", "IBMPlexSans-Regular"),
                mono: bundled_fallback("Lilex", "Lilex-Regular"),
            },
            false,
        );
    };
    // SAFETY: `fc` is live and returns a newly allocated `FcConfig*`, asserted non-null and
    // destroyed once before return.
    let config = unsafe { (fc.config_create)() };
    assert!(!config.is_null(), "FcConfigCreate returned null");
    for path in font_paths {
        let cpath = CString::new(path.to_str().expect("UTF-8 test font path")).unwrap();
        // SAFETY: `config` is a live `FcConfig*` and `cpath` is a live NUL-terminated path string.
        let added = unsafe { (fc.app_font_add_file)(config, cpath.as_bytes_with_nul().as_ptr()) };
        assert_ne!(
            added,
            0,
            "FcConfigAppFontAddFile failed for {}",
            path.display()
        );
    }
    // SAFETY: `config` is a live non-null `FcConfig*`.
    let _ = unsafe { (fc.build_fonts)(config) };
    let sans_from_fc = fc.pick_from_config(
        config,
        "sans-serif",
        false,
        "IBM Plex Sans",
        "IBMPlexSans-Regular",
    );
    let mono_from_fc = fc.pick_from_config(config, "monospace", true, "Lilex", "Lilex-Regular");
    // SAFETY: `config` is a live non-null `FcConfig*` owned by this function and destroyed once.
    unsafe { (fc.config_destroy)(config) };
    let used_fc_sans = sans_from_fc.is_some();
    (
        ResolvedFallbacks {
            sans: sans_from_fc
                .unwrap_or_else(|| bundled_fallback("IBM Plex Sans", "IBMPlexSans-Regular")),
            mono: mono_from_fc.unwrap_or_else(|| bundled_fallback("Lilex", "Lilex-Regular")),
        },
        used_fc_sans,
    )
}
