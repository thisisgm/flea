use super::{heif, heif_present, LIBHEIF, PLANE_RAN};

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
