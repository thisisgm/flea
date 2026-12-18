use super::{heif, heif_present, LIBHEIF, PLANE_RAN};
use crate::tiff_preview_fixtures as fixtures;

#[test]
fn quick_look_raster_refuses_tiffs_over_the_shared_budget() {
    let raster = super::picture_raster();
    for bytes in fixtures::oversized() {
        assert_eq!(
            raster(&bytes, (8, 8)).unwrap_err(),
            "TIFF exceeds the decode budget"
        );
    }
}

#[test]
fn quick_look_raster_decodes_small_tiffs() {
    let raster = super::picture_raster();
    for big in [false, true] {
        let image = raster(&fixtures::small(big, 1), (8, 8)).unwrap();
        assert_eq!((image.size(0).width.0, image.size(0).height.0), (2, 1));
    }
}

// An opaque picture that shrinks reads libheif's RGB plane; every held byte matches the RGBA path's.
#[test]
fn the_opaque_plane_path_holds_what_the_rgba_path_holds() {
    if !heif_present(LIBHEIF) {
        eprintln!("skipped: {LIBHEIF} is not installed");
        return;
    }
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../src/backend/imageformats_fixtures/image-avif.avif"
    );
    let bytes = std::fs::read(fixture).unwrap();
    let heif = heif(LIBHEIF).unwrap();
    for at in [(160, 120), (97, 61), (1, 1)] {
        let plane = heif.decode_with(&bytes, at, true).unwrap();
        assert!(PLANE_RAN.get(), "{at:?} took the RGBA path");
        let rgba = heif.decode_with(&bytes, at, false).unwrap();
        assert!(!PLANE_RAN.get(), "{at:?}");
        assert_eq!(plane.size(0), rgba.size(0), "{at:?}");
        let (plane, rgba) = (plane.as_bytes(0).unwrap(), rgba.as_bytes(0).unwrap());
        assert_eq!(plane, rgba, "{at:?}");
    }
}
