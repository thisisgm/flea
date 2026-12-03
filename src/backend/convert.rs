// File conversion, delegated to ImageMagick for images and PDF, and to FFmpeg for audio and
// video. One tool does each half, keeping hard rule 1's single-responsibility design intact.
use flea::ui_logic_print_convert::{output, wheel};
use std::path::Path;

const MAGICK: &str = "magick";
const FFMPEG: &str = "ffmpeg";

fn is_on_path(binary: &str) -> bool {
    let path = std::env::var("PATH").unwrap_or_default();
    path.split(':')
        .filter(|d| !d.is_empty())
        .any(|d| flea::bytename::view(d).join(binary).is_file())
}

pub fn available() -> bool {
    is_on_path(MAGICK) || is_on_path(FFMPEG)
}

pub fn ffmpeg_available() -> bool {
    is_on_path(FFMPEG)
}

pub fn is_media(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(wheel::is_media_ext)
}

pub fn available_for(input: &Path, dest: &Path) -> bool {
    let dest_ext = dest.extension().and_then(|e| e.to_str()).unwrap_or("");
    if wheel::is_ffmpeg_conversion(input, dest_ext) {
        is_on_path(FFMPEG)
    } else {
        is_on_path(MAGICK)
    }
}

pub fn ffmpeg_argv(input: &Path, dest: &Path, strip: bool, quiet: bool) -> Vec<String> {
    let mut a = vec![FFMPEG.to_string(), "-nostdin".to_string(), "-y".to_string()];
    if quiet {
        a.extend(["-nostats".into(), "-loglevel".into(), "error".into()]);
    }
    a.extend(["-i".into(), input.to_string_lossy().into_owned()]);
    if strip {
        a.extend([
            "-map_metadata".into(),
            "-1".into(),
            "-map_metadata:s".into(),
            "-1".into(),
            "-map_chapters".into(),
            "-1".into(),
        ]);
    }
    a.push(dest.to_string_lossy().into_owned());
    a
}

// No format argument: magick reads the codec off dest's extension, so a second source of truth for
// the same fact would only be something to disagree with.
pub fn argv(input: &Path, dest: &Path, strip: bool) -> Vec<String> {
    let dest_ext = dest.extension().and_then(|e| e.to_str()).unwrap_or("");
    if wheel::is_ffmpeg_conversion(input, dest_ext) && is_on_path(FFMPEG) {
        return ffmpeg_argv(input, dest, strip, false);
    }
    let mut a = vec![MAGICK.to_string()];
    a.extend(output::MAGICK_LITERAL.map(String::from));
    a.extend(["-read".into(), output::magick_input(input)]);
    if strip {
        a.push("-strip".to_string());
    }
    a.push(output::magick_output(dest));
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_argv_names_magick_and_carries_strip_only_when_it_was_asked_for() {
        let plain = argv(Path::new("/x/a.heic"), Path::new("/x/a.jpg"), false);
        assert_eq!(
            plain,
            vec![
                "magick",
                "-define",
                "filename:literal=true",
                "-read",
                "/x/a.heic",
                "/x/a.jpg"
            ]
        );
        let stripped = argv(Path::new("/x/a.heic"), Path::new("/x/a.jpg"), true);
        assert_eq!(
            stripped,
            vec![
                "magick",
                "-define",
                "filename:literal=true",
                "-read",
                "/x/a.heic",
                "-strip",
                "/x/a.jpg"
            ]
        );
        // No format flag anywhere: the destination's own extension is what magick reads.
        assert!(!plain.iter().any(|s| s == "-format"));
    }

    #[test]
    fn media_detection_and_ffmpeg_argv_cover_strip_and_quiet_flags() {
        assert!(is_media(Path::new("/x/clip.mp4")));
        assert!(is_media(Path::new("/x/song.FLAC")));
        assert!(!is_media(Path::new("/x/photo.png")));

        let args = ffmpeg_argv(Path::new("/x/in.mp4"), Path::new("/x/out.gif"), true, true);
        assert_eq!(
            args,
            vec![
                "ffmpeg",
                "-nostdin",
                "-y",
                "-nostats",
                "-loglevel",
                "error",
                "-i",
                "/x/in.mp4",
                "-map_metadata",
                "-1",
                "-map_metadata:s",
                "-1",
                "-map_chapters",
                "-1",
                "/x/out.gif",
            ]
        );
    }
}
