//! With no bubblewrap the preview worker cannot start, and every picture answers no-sandbox rather than decoding anywhere.
use flea_gui::g2::doc_preview::{pdf_jail::Document, poppler::Failure};
use flea_gui::g2::quick_look_overlay::jail::{self, Mode};
use flea_gui::g2::quick_look_overlay::RasterRefusal;
use std::path::PathBuf;

use super::child::run_child;
use super::g2_pv1_jail::sandbox;

#[test]
fn without_bubblewrap_every_kind_fails_closed() {
    let dir = sandbox::Dir::new();
    let empty = dir.path("bin");
    std::fs::create_dir(&empty).unwrap();
    let png = dir.path("photo.png");
    image::RgbaImage::from_pixel(40, 30, image::Rgba([10, 20, 30, 255]))
        .save(&png)
        .unwrap();
    let page = dir.path("page.pdf");
    std::fs::write(&page, super::pdf_inputs::pdf(&[super::pdf_inputs::LETTER])).unwrap();
    let svg = dir.path("drawing.svg");
    std::fs::write(
        &svg,
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>"#,
    )
    .unwrap();
    run_child("g2_pv1_jail_closed::fails_closed_child", |child| {
        child.current_dir(dir.path(".")).env("PATH", &empty);
    })
    .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
#[ignore = "run with an empty PATH by without_bubblewrap_every_kind_fails_closed"]
fn fails_closed_child() {
    let dir = std::env::current_dir().unwrap();
    let png = dir.join("photo.png");
    let svg = dir.join("drawing.svg");
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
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
        assert_eq!(
            Document::open(&dir.join("page.pdf")).err(),
            Some(Failure::NoSandbox),
            "a PDF is never read outside the sandbox"
        );
        let picture = std::fs::File::open(&png).unwrap();
        assert!(jail::picture(&picture, super::g2_pv1_jail_pdf::ASK).is_none());
    }
}
