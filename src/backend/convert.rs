// ImageMagick converts the image and optionally strips its metadata in the same pass.
use flea::ui_logic_print_convert::output;
use std::path::Path;

const MAGICK: &str = "magick";
pub fn available() -> bool {
    let path = std::env::var("PATH").unwrap_or_default();
    path.split(':')
        .filter(|d| !d.is_empty())
        .any(|d| flea::bytename::view(d).join(MAGICK).is_file())
}

// ImageMagick chooses the output codec from the destination extension.
pub fn argv(input: &Path, dest: &Path, strip: bool) -> Vec<String> {
    let mut a = vec![MAGICK.to_string()];
    a.extend(output::MAGICK_LITERAL.map(String::from));
    a.extend(["-read".into(), output::magick_input(input)]);
    if strip {
        a.extend(output::MAGICK_STRIP.map(String::from));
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
                "-auto-orient",
                "-strip",
                "-orient",
                "Undefined",
                "/x/a.jpg"
            ]
        );
        // No format flag anywhere: the destination's own extension is what magick reads.
        assert!(!plain.iter().any(|s| s == "-format"));
    }
}
