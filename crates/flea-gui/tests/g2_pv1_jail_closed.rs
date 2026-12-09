//! With no bubblewrap the preview worker cannot start, and every picture answers no-sandbox rather than decoding anywhere.
use flea_gui::g2::quick_look_overlay::jail::{self, Mode};
use flea_gui::g2::quick_look_overlay::RasterRefusal;
use std::path::PathBuf;

// The jail suite's fixtures; this suite takes only its directory.
#[allow(dead_code)]
#[path = "g2_pv1_jail/sandbox.rs"]
mod sandbox;

// Its own test binary, because the empty PATH and the stopped worker last for the whole process.
#[test]
fn without_bubblewrap_every_kind_fails_closed() {
    let dir = sandbox::Dir::new();
    let empty = dir.path("bin");
    std::fs::create_dir(&empty).unwrap();
    std::env::set_var("PATH", &empty);
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    let png = dir.path("photo.png");
    image::RgbaImage::from_pixel(40, 30, image::Rgba([10, 20, 30, 255]))
        .save(&png)
        .unwrap();
    let svg = dir.path("drawing.svg");
    std::fs::write(
        &svg,
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>"#,
    )
    .unwrap();
    // Past three failed starts the session stops trying, and the answer stays the same.
    for _ in 0..4 {
        for (path, mode) in [
            (&png, Mode::First),
            (&png, Mode::Sharp),
            (&svg, Mode::Vector),
        ] {
            assert_eq!(
                jail::decode(path, (20, 15), mode, &|| true).err(),
                Some(RasterRefusal::NoSandbox)
            );
        }
    }
}
