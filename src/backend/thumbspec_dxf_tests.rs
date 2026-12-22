use super::Thumbnailers;
use crate::backend::aliases::Aliases;
use crate::backend::imgthumb::{handoff, ImageFormat};

fn aliases() -> Aliases {
    Aliases::from_str("")
}

#[test]
fn native_dxf_priority_matches_all_spellings_and_names() {
    for mime in [
        "image/vnd.dxf",
        "application/dxf",
        "image/x-dxf",
        "application/x-dxf",
    ] {
        assert_eq!(
            handoff::native_priority_format(mime),
            Some(ImageFormat::Dxf),
            "{mime}"
        );
    }
    assert_eq!(handoff::native_priority_format("image/png"), None);
    for name in ["plan.dxf", "PLAN.DXF", "dir/plan.Dxf"] {
        assert_eq!(handoff::native_priority_mime(name), Some("image/vnd.dxf"));
    }
    assert_eq!(handoff::native_priority_mime(".dxf"), None);
    assert_eq!(handoff::native_priority_mime("plan.dxf.bak"), None);
}

#[test]
fn listing_mime_prefers_native_dxf_over_an_external_thumbnailer() {
    let a = aliases();
    let body = "[Thumbnailer Entry]\nTryExec=/bin/sh\nExec=/bin/sh -i %i -o %o -s %s\nMimeType=image/vnd.dxf;\n";
    let table =
        Thumbnailers::from_entries(&[("dxf.thumbnailer".to_string(), body.to_string())], &a);
    assert!(table.for_mime("image/vnd.dxf", &a).is_some());
    assert_eq!(
        table.listing_mime("plan.dxf", Some("image/vnd.dxf"), &a),
        Some("image/vnd.dxf")
    );
    assert_eq!(
        table.listing_mime("plan.dxf", Some("application/dxf"), &a),
        Some("application/dxf")
    );
    assert_eq!(
        table.listing_mime("plan.dxf", None, &a),
        Some("image/vnd.dxf")
    );
    assert_eq!(
        table.listing_mime("plan.dxf", Some("application/octet-stream"), &a),
        Some("image/vnd.dxf")
    );
}
