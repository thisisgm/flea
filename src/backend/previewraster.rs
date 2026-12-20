//! A transient, sized preview through the existing thumbnail sandbox, without replacing the shared 256 px cache.
use super::{
    aliases::Aliases,
    child::{run_with_timeout, Ran},
    imgthumb::handoff,
    mime::Db,
    rastertemp::{preview_dir, MAX_OUTPUT_BYTES},
    thumbargv, thumbbind,
    thumbspec::Thumbnailers,
    thumbwrite,
    workerlink::worker_shape,
};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::LazyLock,
};

struct Tables {
    aliases: Aliases,
    mime: Db,
    specs: Thumbnailers,
}
fn tables() -> &'static Tables {
    static TABLES: LazyLock<Tables> = LazyLock::new(|| {
        let aliases = Aliases::load();
        let specs = Thumbnailers::load(&aliases);
        Tables {
            aliases,
            mime: Db::load(),
            specs,
        }
    });
    &TABLES
}

struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        if self.0.is_absolute() && self.0.file_name().is_some() {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

/// The caller bounds concurrency and decodes the returned PNG under its existing pixel bound.
pub fn generate(path: &Path, size: u32) -> Option<Vec<u8>> {
    let edge = flea::ui_logic_preview_core::pixels::MAX_RASTER_EDGE;
    if !(1..=edge).contains(&size) || !path.is_absolute() || !super::sandbox::available() {
        return None;
    }
    generate_in(
        path,
        size,
        tables(),
        super::rawpreview::cache_dir,
        preview_dir,
    )
}

fn generate_in(
    path: &Path,
    size: u32,
    tables: &Tables,
    raw_dir: impl FnOnce() -> PathBuf,
    output_dir: impl FnOnce() -> PathBuf,
) -> Option<Vec<u8>> {
    let name = path.file_name()?.to_str()?;
    // DXF runs only in the jailed image worker, never through an external DXF thumbnailer.
    if handoff::native_priority_mime(name).is_some() {
        return None;
    }
    let mime = tables.mime.lookup(name)?;
    if handoff::native_priority_format(tables.aliases.canonical(mime)).is_some() {
        return None;
    }
    let spec = tables.specs.for_mime(mime, &tables.aliases)?;
    if tables.specs.raw_route(mime, &tables.aliases).is_some() {
        let copy = super::rawpreview::ensure_in(&raw_dir(), path)?;
        return read(&copy.file);
    }
    if super::tiffbudget::image_mime(&tables.aliases, mime) && !flea::tiffbudget::admit(path) {
        return None;
    }
    let dir = output_dir();
    if !dir.is_absolute() {
        return None;
    }
    std::fs::create_dir_all(&dir).ok()?;
    let output = Temporary(thumbwrite::exclusive_temp(&dir)?);
    let requested = requested_size(mime, spec, size);
    let (input, argv) = thumbargv::argv(spec, path, &output.0, requested)?;
    let full = thumbbind::wrap(&argv, &input, &output.0)?;
    let ran = run_with_timeout(&full, super::thumbs::JOB_TIMEOUT);
    if !matches!(ran, Ran::Succeeded) {
        return None;
    }
    read(&output.0)
}

fn read(path: &Path) -> Option<Vec<u8>> {
    let file = super::regfile::open_regular(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_OUTPUT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (!bytes.is_empty() && bytes.len() <= MAX_OUTPUT_BYTES).then_some(bytes)
}

/// Private launcher mode used only by physical preview refinement.
pub fn run(args: &[String]) -> i32 {
    use std::io::Write;
    let [path, size] = args else {
        return 2;
    };
    let Some(size) = size.parse::<u32>().ok() else {
        return 2;
    };
    let Some(bytes) = generate(&flea::bytename::view(path), size) else {
        return 1;
    };
    if std::io::stdout().lock().write_all(&bytes).is_ok() {
        0
    } else {
        1
    }
}

fn requested_size(mime: &str, spec: &super::thumbspec::Spec, size: u32) -> u32 {
    if mime.starts_with("video/") && worker_shape(spec).is_some() {
        0
    } else {
        size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{backend::testdir::TestDir, tiff_preview_fixtures as fixtures};

    fn test_tables(exec: &str) -> Tables {
        let aliases = Aliases::load();
        let body = format!(
            "[Thumbnailer Entry]\nExec={exec}\nMimeType=image/tiff;image/png;image/jpeg;\n"
        );
        let specs = Thumbnailers::from_entries(&[("test.thumbnailer".into(), body)], &aliases);
        assert!(specs.for_mime("image/png", &aliases).is_some());
        Tables {
            mime: Db::from_str(
                "50:image/tiff:*.tiff\n50:image/png:*.png\n50:image/x-canon-cr2:*.cr2\n",
            ),
            aliases,
            specs,
        }
    }

    #[test]
    fn preview_raster_refuses_tiff_limits_before_helper_setup() {
        let root = TestDir::new("raster-tiff-budget");
        let tables = test_tables("/usr/bin/true %i %o");
        let path = root.join("renamed.png");
        for bytes in fixtures::oversized() {
            std::fs::write(&path, bytes).unwrap();
            let result = generate_in(&path, 32, &tables, || root.join("raw"), || {
                panic!("helper setup")
            });
            assert!(result.is_none());
        }
    }

    #[test]
    fn preview_raster_extracts_raw_jpeg_before_enforcing_the_tiff_budget() {
        use crate::backend::rawtiff::tests::{pair, Ev, Tb};

        let root = TestDir::new("raster-raw-tiff-budget");
        let tables = test_tables("/usr/bin/true %i %o");
        let jpeg = include_bytes!("../../crates/flea-gui/tests/fixtures/ey545-image-jpg.jpg");
        let mut raw = Tb::new(true);
        let offset = raw.blob(jpeg);
        let dimensions = [(256, Ev::T(4, 11_000)), (257, Ev::T(4, 10_000))];
        let mut entries = Vec::from(dimensions);
        entries.extend(pair(offset, jpeg.len()));
        let ifd = raw.ifd(entries, 0);
        raw.set_ifd0(ifd);

        let path = root.join("preview.cr2");
        std::fs::write(&path, &raw.b).unwrap();
        assert!(!flea::tiffbudget::admit(&path));
        let generate = |path: &Path| {
            generate_in(path, 32, &tables, || root.join("raw"), || {
                panic!("helper setup")
            })
        };
        assert_eq!(generate(&path).as_deref(), Some(jpeg.as_slice()));

        let path = root.join("plain.tiff");
        std::fs::write(&path, &raw.b).unwrap();
        assert!(generate(&path).is_none());

        let path = root.join("bare.cr2");
        std::fs::write(&path, &fixtures::oversized()[0]).unwrap();
        assert!(generate(&path).is_none());
    }

    #[test]
    fn preview_raster_decodes_small_tiffs() {
        if !Path::new("/usr/bin/magick").is_file() || crate::backend::sandboxprobe::skipped() {
            return;
        }
        let root = TestDir::new("raster-tiff-small");
        let tables = test_tables("/usr/bin/magick %i -resize %sx%s PNG:%o");
        let path = root.join("small.tiff");
        for big in [false, true] {
            std::fs::write(&path, fixtures::small(big, 1)).unwrap();
            let image = generate_in(&path, 32, &tables, || root.join("raw"), || {
                root.join("output")
            })
            .unwrap();
            assert!(image.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
    }

    #[test]
    fn preview_quality_video_skips_thumbnail_downscaling() {
        let spec = super::super::thumbspec::Spec {
            exec: vec![
                "ffmpegthumbnailer".into(),
                "-i".into(),
                "%i".into(),
                "-s".into(),
                "%s".into(),
                "-o".into(),
                "%o".into(),
            ],
        };
        assert_eq!(requested_size("video/mp4", &spec, 512), 0);
        assert_eq!(requested_size("image/png", &spec, 512), 512);
    }
    #[test]
    fn preview_quality_helper_refuses_invalid_requests_before_opening() {
        assert_eq!(run(&[]), 2);
        assert_eq!(run(&["/unopened".into(), "nan".into()]), 2);
        assert!(generate(Path::new("relative"), 512).is_none());
        assert!(generate(Path::new("/unopened"), 0).is_none());
        assert!(generate(Path::new("/unopened"), 8193).is_none());
    }
}
