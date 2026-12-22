use super::ImageFormat;
use ImageFormat::{AudioArt, Font, Hdr, Jpeg, Png, Psd, Qoi, Tga, Webp, ZipThumb};

const EXTENSIONS: &[(&str, &str, ImageFormat)] = &[
    ("jpg", "image/jpeg", Jpeg),
    ("jpeg", "image/jpeg", Jpeg),
    ("jpe", "image/jpeg", Jpeg),
    ("png", "image/png", Png),
    ("webp", "image/webp", Webp),
    ("qoi", "image/qoi", Qoi),
    ("kra", "application/x-krita", ZipThumb),
    ("ora", "image/openraster", ZipThumb),
    ("cbz", "application/vnd.comicbook+zip", ZipThumb),
    ("epub", "application/epub+zip", ZipThumb),
    ("odt", "application/vnd.oasis.opendocument.text", ZipThumb),
    (
        "ods",
        "application/vnd.oasis.opendocument.spreadsheet",
        ZipThumb,
    ),
    (
        "odp",
        "application/vnd.oasis.opendocument.presentation",
        ZipThumb,
    ),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ZipThumb,
    ),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ZipThumb,
    ),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ZipThumb,
    ),
    ("mp3", "audio/mpeg", AudioArt),
    ("flac", "audio/flac", AudioArt),
    ("m4a", "audio/mp4", AudioArt),
    ("ogg", "audio/ogg", AudioArt),
    ("opus", "audio/x-opus+ogg", AudioArt),
    ("ttf", "font/ttf", Font),
    ("otf", "font/otf", Font),
    ("ttc", "font/collection", Font),
    ("psd", "image/vnd.adobe.photoshop", Psd),
    ("psb", "image/vnd.adobe.photoshop", Psd),
    ("hdr", "image/vnd.radiance", Hdr),
    ("tga", "image/x-tga", Tga),
];

const ALIASES: &[(&str, &[&str])] = &[
    ("image/openraster", &["application/x-openraster"]),
    ("application/vnd.comicbook+zip", &["application/x-cbz"]),
    (
        "audio/mpeg",
        &["audio/mp3", "audio/x-mp3", "audio/x-mpeg", "audio/x-mpg"],
    ),
    ("audio/flac", &["audio/x-flac"]),
    ("audio/mp4", &["audio/m4a", "audio/x-m4a"]),
    (
        "audio/ogg",
        &["audio/vorbis", "audio/x-vorbis", "audio/x-vorbis+ogg"],
    ),
    ("audio/x-opus+ogg", &["audio/opus"]),
    (
        "font/ttf",
        &[
            "application/x-font-ttf",
            "application/x-truetype-font",
            "font/sfnt",
        ],
    ),
    (
        "font/otf",
        &["application/x-font-otf", "application/vnd.ms-opentype"],
    ),
    ("font/collection", &["application/x-font-ttc"]),
    (
        "image/vnd.adobe.photoshop",
        &[
            "application/photoshop",
            "application/x-photoshop",
            "image/photoshop",
            "image/psd",
            "image/x-photoshop",
            "image/x-psd",
        ],
    ),
    ("image/vnd.radiance", &["image/x-hdr", "image/x-radiance"]),
    (
        "image/x-tga",
        &[
            "application/tga",
            "application/x-targa",
            "application/x-tga",
            "image/targa",
            "image/tga",
            "image/x-targa",
        ],
    ),
];

pub(in crate::backend) fn fallback_format(mime: &str) -> Option<ImageFormat> {
    let mime = ALIASES
        .iter()
        .find(|(_, aliases)| aliases.contains(&mime))
        .map_or(mime, |(canonical, _)| canonical);
    EXTENSIONS
        .iter()
        .find(|entry| entry.1 == mime)
        .map(|entry| entry.2)
}

// Try equivalent declarations for the same file type when shared-mime-info omits an alias.
pub(in crate::backend) fn fallback_aliases(mime: &str) -> &'static [&'static str] {
    ALIASES
        .iter()
        .find(|entry| entry.0 == mime)
        .map_or(&[], |entry| entry.1)
}

pub(in crate::backend) fn fallback_mime(name: &str) -> Option<&'static str> {
    let name = flea::bytename::display(name);
    let extension = name.rsplit_once('.')?.1;
    EXTENSIONS
        .iter()
        .find(|entry| entry.0.eq_ignore_ascii_case(extension))
        .map(|entry| entry.1)
}

pub(super) fn standard_image(mime: &str) -> Option<ImageFormat> {
    match mime {
        "image/jpeg" => Some(Jpeg),
        "image/png" => Some(Png),
        "image/webp" => Some(Webp),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_skips_to_the_installed_specialist_for_a_fallback_extension() {
        use crate::backend::{aliases::Aliases, thumbspec::Thumbnailers};

        let aliases = Aliases::from_str("");
        let entry = (
            "radiance.thumbnailer".to_owned(),
            "[Thumbnailer Entry]\nExec=/usr/bin/true %i %o %s\nMimeType=image/x-hdr;".to_owned(),
        );
        let specs = Thumbnailers::from_entries(&[entry], &aliases);
        let mime = specs.listing_mime("studio.hdr", None, &aliases).unwrap();
        assert_eq!(mime, "image/x-hdr");
        assert!(specs.for_mime(mime, &aliases).is_some());

        let specs = Thumbnailers::from_entries(&[], &aliases);
        let mime = specs.listing_mime("studio.hdr", None, &aliases).unwrap();
        assert_eq!(fallback_format(mime), Some(Hdr));
    }

    #[test]
    fn extension_routes_and_wire_ids() {
        for &(extension, mime, format) in EXTENSIONS {
            let name = format!("fixture.{}", extension.to_ascii_uppercase());
            assert_eq!(fallback_mime(&name), Some(mime));
            assert_eq!(fallback_format(mime), Some(format));
        }
        assert_eq!(fallback_mime("fixture.zip"), None);
        assert_eq!(fallback_format("application/zip"), None);
        for (id, format) in (6..=11).zip([ZipThumb, AudioArt, Font, Psd, Hdr, Tga]) {
            assert_eq!(format.as_byte(), id);
            assert_eq!(ImageFormat::from_byte(id), Some(format));
        }
    }
}
