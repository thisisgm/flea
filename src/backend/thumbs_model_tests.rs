use super::*;
use crate::backend::{aliases::Aliases, thumbspec::Thumbnailers};

#[test]
fn native_route_covers_missing_globs_and_keeps_provider_priority() {
    let aliases = Aliases::from_str("");
    let empty = Thumbnailers::from_entries(&[], &aliases);
    for extension in [
        "STL", "3mf", "obj", "ply", "glb", "gltf", "amf", "gcode", "gco", "bgcode",
    ] {
        let name = format!("model.{extension}");
        assert_eq!(empty.listing_mime(&name, None, &aliases), Some(MIME));
    }
    assert_eq!(empty.listing_mime("program.g", None, &aliases), None);
    assert_eq!(
        empty.listing_mime("drawing.obj", Some("application/x-tgif"), &aliases),
        Some(MIME)
    );
    assert_eq!(
        empty.listing_mime("picture.WEBP", None, &aliases),
        Some("image/webp")
    );
    assert_eq!(
        empty.listing_mime("picture.qoi", None, &aliases),
        Some("image/qoi")
    );

    let providers = Thumbnailers::from_entries(&[(
        "external.thumbnailer".into(),
        "[Thumbnailer Entry]\nExec=/usr/bin/true\nMimeType=model/obj;model/ply;model/3mf;image/webp;".into(),
    )], &aliases);
    for (name, guessed, chosen) in [
        ("mesh.obj", Some("application/x-tgif"), "model/obj"),
        ("mesh.ply", None, "model/ply"),
        ("project.3mf", Some("model/3mf"), "model/3mf"),
        ("image.webp", None, "image/webp"),
    ] {
        let mime = providers.listing_mime(name, guessed, &aliases).unwrap();
        assert_eq!(mime, chosen);
        assert!(providers.for_mime(mime, &aliases).is_some());
    }
}
