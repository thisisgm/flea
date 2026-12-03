//! Tangerine-style format conversion matrix shared by the action wheel and backend.
use std::path::Path;

pub const IMAGES: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "heic", "tiff", "svg", "avif", "bmp",
];
pub const IMAGE_TARGETS: &[&str] = &["jpg", "png", "webp", "heic", "tiff", "avif", "bmp", "pdf"];
pub const AUDIO: &[&str] = &["mp3", "m4a", "wav", "flac", "ogg", "opus", "aiff", "wma"];
pub const VIDEO: &[&str] = &["mp4", "mov", "mkv", "webm", "avi", "wmv"];
pub const VIDEO_TARGETS: &[&str] = &["mp4", "mov", "mkv", "webm", "avi", "wmv", "gif", "mp3"];
pub const PDF_TARGETS: &[&str] = &["jpg", "png", "webp", "tiff"];
pub const OFFICE: &[&str] = &[
    "doc", "docx", "odt", "rtf", "xls", "xlsx", "ods", "ppt", "pptx", "odp",
];

pub fn normalize_ext(ext: &str) -> String {
    let e = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if e == "jpeg" {
        "jpg".to_owned()
    } else {
        e
    }
}

/// Extension of a filename, preserving dotfiles (e.g. `.profile` -> `""`).
pub fn extension_of(name: &str) -> String {
    let leaf = name.rsplit('/').next().unwrap_or(name);
    match leaf.rfind('.') {
        Some(dot) if dot > 0 => leaf[dot + 1..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub fn is_audio_or_video_ext(ext: &str) -> bool {
    let e = normalize_ext(ext);
    AUDIO.contains(&e.as_str()) || VIDEO.contains(&e.as_str())
}

pub fn is_media_ext(ext: &str) -> bool {
    let e = normalize_ext(ext);
    e == "gif" || is_audio_or_video_ext(&e)
}

/// True when `ffmpeg` handles this source-to-target pair (audio/video or gif<->video).
pub fn is_ffmpeg_conversion(source: &Path, target_format: &str) -> bool {
    let src = extension_of(&source.to_string_lossy());
    is_audio_or_video_ext(&src) || is_audio_or_video_ext(target_format)
}

/// Compatible output formats for `ext`, excluding the normalized input itself.
pub fn conversion_formats(ext: &str) -> Vec<&'static str> {
    let e = normalize_ext(ext);
    let targets: &[&str] = if IMAGES.contains(&e.as_str()) {
        IMAGE_TARGETS
    } else if AUDIO.contains(&e.as_str()) {
        AUDIO
    } else if VIDEO.contains(&e.as_str()) {
        VIDEO_TARGETS
    } else if e == "gif" {
        VIDEO
    } else if e == "pdf" {
        PDF_TARGETS
    } else if OFFICE.contains(&e.as_str()) {
        &["pdf"]
    } else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(targets.len());
    for &fmt in targets {
        if fmt != e && !out.contains(&fmt) {
            out.push(fmt);
        }
    }
    out
}

pub fn format_label(fmt: &str) -> String {
    match fmt {
        "jpg" => "JPEG".into(),
        "png" => "PNG".into(),
        "webp" => "WebP".into(),
        "heic" => "HEIC".into(),
        "tiff" => "TIFF".into(),
        "avif" => "AVIF".into(),
        "bmp" => "BMP".into(),
        "pdf" => "PDF".into(),
        "mp3" => "MP3".into(),
        "m4a" => "M4A".into(),
        "wav" => "WAV".into(),
        "flac" => "FLAC".into(),
        "ogg" => "OGG".into(),
        "opus" => "Opus".into(),
        "aiff" => "AIFF".into(),
        "wma" => "WMA".into(),
        "mp4" => "MP4".into(),
        "mov" => "MOV".into(),
        "mkv" => "MKV".into(),
        "webm" => "WebM".into(),
        "avi" => "AVI".into(),
        "wmv" => "WMV".into(),
        "gif" => "GIF".into(),
        other => other.to_ascii_uppercase(),
    }
}

pub fn format_glyph(fmt: &str) -> &'static str {
    if IMAGES.contains(&fmt) {
        "image"
    } else if AUDIO.contains(&fmt) {
        "music"
    } else if VIDEO.contains(&fmt) || fmt == "gif" {
        "film"
    } else {
        "file-text"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_matches_tangerine_and_office_targets() {
        assert_eq!(
            conversion_formats("jpg"),
            ["png", "webp", "heic", "tiff", "avif", "bmp", "pdf"]
        );
        assert_eq!(
            conversion_formats("jpeg"),
            ["png", "webp", "heic", "tiff", "avif", "bmp", "pdf"]
        );
        assert_eq!(
            conversion_formats("mp4"),
            ["mov", "mkv", "webm", "avi", "wmv", "gif", "mp3"]
        );
        assert_eq!(
            conversion_formats("mp3"),
            ["m4a", "wav", "flac", "ogg", "opus", "aiff", "wma"]
        );
        assert_eq!(conversion_formats("gif"), VIDEO);
        assert_eq!(conversion_formats("pdf"), PDF_TARGETS);
        assert_eq!(conversion_formats("docx"), ["pdf"]);
        assert!(conversion_formats("bin").is_empty());
        assert!(conversion_formats("").is_empty());
        assert_eq!(extension_of(".profile"), "");
        assert_eq!(extension_of("dir.v1/photo.JPEG"), "jpeg");
        assert!(is_ffmpeg_conversion(Path::new("/a/clip.mp4"), "gif"));
        assert!(is_ffmpeg_conversion(Path::new("/a/anim.gif"), "mp4"));
        assert!(!is_ffmpeg_conversion(Path::new("/a/shot.png"), "jpg"));
    }
}
