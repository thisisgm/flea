use super::{jpeglib, open_lib, turbo, Codecs};
use std::ffi::CStr;

pub(super) fn soname_present(soname: &CStr) -> bool {
    open_lib(soname).is_some_and(|lib| {
        // SAFETY: lib is the reference acquired by this probe.
        assert_eq!(unsafe { libc::dlclose(lib) }, 0, "close {soname:?}");
        true
    })
}

pub(super) fn jpeg_codecs_for_tests() -> (Option<turbo::TurboLib>, Option<jpeglib::JpegLib>, Codecs) {
    assert_eq!(turbo::SONAME, c"libturbojpeg.so.0");
    assert_eq!(jpeglib::SONAME, c"libjpeg.so.62");
    let turbo = soname_present(c"libturbojpeg.so.0")
        .then(|| turbo::TurboLib::load(turbo::SONAME).expect("load installed libturbojpeg.so.0"));
    let jpeg62 = soname_present(c"libjpeg.so.62")
        .then(|| jpeglib::JpegLib::load(jpeglib::SONAME).expect("load installed libjpeg.so.62"));
    let codecs = Codecs::load().expect("codecs");
    if turbo.is_some() || jpeg62.is_some() {
        assert!(codecs.jpeg.is_some(), "select an installed JPEG codec");
    }
    (turbo, jpeg62, codecs)
}
