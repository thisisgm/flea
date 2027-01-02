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

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

unsafe fn load_sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
    let ptr = unsafe { dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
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
        unsafe { dlclose(self.handle) };
    }
}

impl FcApi {
    fn open() -> Option<Self> {
        let handle = unsafe { dlopen(c"libfontconfig.so.1".as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if handle.is_null() {
            return None;
        }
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
            unsafe { dlclose(handle) };
        }
        api
    }

    fn pick_from_config(
        &self,
        config: *mut c_void,
        generic: &str,
        family: &str,
        postscript: &str,
    ) -> Option<Vec<u8>> {
        let query = CString::new(format!("{generic}:lang=en:scalable=true")).ok()?;
        let pattern = unsafe { (self.name_parse)(query.as_bytes_with_nul().as_ptr()) };
        if pattern.is_null() {
            return None;
        }
        let mut found = None;
        if unsafe { (self.config_sub)(config, pattern, FC_MATCH_PATTERN) } != 0 {
            unsafe { (self.default_sub)(pattern) };
            let mut status = 1;
            let set =
                unsafe { (self.font_sort)(config, pattern, 0, std::ptr::null_mut(), &mut status) };
            if !set.is_null() {
                let count = unsafe { (*set).nfont.max(0) as usize };
                for idx in 0..count {
                    let face = unsafe { *(*set).fonts.add(idx) };
                    if face.is_null() {
                        continue;
                    }
                    let mut fam_ptr: *const c_char = std::ptr::null();
                    if unsafe { (self.get_str)(face, c"family".as_ptr(), 0, &mut fam_ptr) }
                        == FC_RESULT_MATCH
                        && !fam_ptr.is_null()
                        && let Ok(fam) = unsafe { CStr::from_ptr(fam_ptr) }.to_str()
                        && is_symbol_name(fam)
                    {
                        continue;
                    }
                    let mut file_ptr: *const c_char = std::ptr::null();
                    if unsafe { (self.get_str)(face, c"file".as_ptr(), 0, &mut file_ptr) }
                        != FC_RESULT_MATCH
                        || file_ptr.is_null()
                    {
                        continue;
                    }
                    let Ok(file) = unsafe { CStr::from_ptr(file_ptr) }.to_str() else {
                        continue;
                    };
                    if is_symbol_name(file) {
                        continue;
                    }
                    let mut face_index = 0;
                    let _ = unsafe { (self.get_int)(face, c"index".as_ptr(), 0, &mut face_index) };
                    let Ok(fc_index) = u32::try_from(face_index) else {
                        continue;
                    };
                    if let Some(bytes) =
                        read_aliased_font(Path::new(file), fc_index, family, postscript)
                    {
                        found = Some(bytes);
                        break;
                    }
                }
                unsafe { (self.set_destroy)(set) };
            }
        }
        unsafe { (self.pat_destroy)(pattern) };
        found
    }
}

/// Resolves both sans-serif and monospace candidates from a single loaded `FcConfig`.
pub(super) fn resolve_via_fontconfig_default() -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let Some(fc) = FcApi::open() else {
        return (None, None);
    };
    let config = unsafe { (fc.init_load)() };
    if config.is_null() {
        return (None, None);
    }
    let sans = fc.pick_from_config(config, "sans-serif", "IBM Plex Sans", "IBMPlexSans-Regular");
    let mono = fc.pick_from_config(config, "monospace", "Lilex", "Lilex-Regular");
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
    let config = unsafe { (fc.config_create)() };
    assert!(!config.is_null(), "FcConfigCreate returned null");
    for path in font_paths {
        let cpath = CString::new(path.to_str().expect("UTF-8 test font path")).unwrap();
        let added = unsafe { (fc.app_font_add_file)(config, cpath.as_bytes_with_nul().as_ptr()) };
        assert_ne!(
            added,
            0,
            "FcConfigAppFontAddFile failed for {}",
            path.display()
        );
    }
    let _ = unsafe { (fc.build_fonts)(config) };
    let sans_from_fc =
        fc.pick_from_config(config, "sans-serif", "IBM Plex Sans", "IBMPlexSans-Regular");
    let mono_from_fc = fc.pick_from_config(config, "monospace", "Lilex", "Lilex-Regular");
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
