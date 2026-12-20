use super::*;
use crate::backend::{aliases::Aliases, testdir::TestDir, thumbspec::Thumbnailers};

fn worker_fixture(dir: &TestDir) -> std::path::PathBuf {
    let exe = dir.join("worker");
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&exe)
        .unwrap();
    exe
}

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

#[test]
fn queued_and_running_model_jobs_discard_replaced_sources() {
    use crate::backend::{thumbcache::Cache, thumbs::Pool};
    use std::{fs, os::unix::fs::MetadataExt, sync::Arc, time::SystemTime};

    let dir = TestDir::new("thumb-model-version");
    let exe = worker_fixture(&dir);
    let aliases = Arc::new(Aliases::from_str(""));
    let tables = Tables {
        specs: Arc::new(Thumbnailers::from_entries(&[], &aliases)),
        aliases,
        cache: Cache::at(dir.join("cache")),
        worker: None,
    };
    let pool = Pool::idle();
    let valid = b"v 0 0 0\nv 10 0 0\nv 0 10 0\nf 1 2 3\n";
    let malformed = b"bad model";
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(600);
    let new = old + Duration::from_secs(1);
    for run_in_flight in [false, true] {
        for refuses in [false, true] {
            let path = dir.join(&format!("{run_in_flight}-{refuses}.obj"));
            let replacement = dir.join("replacement.obj");
            let (original, successor): (&[u8], &[u8]) = if refuses {
                (malformed, valid)
            } else {
                (valid, malformed)
            };
            fs::write(&path, original).unwrap();
            fs::File::open(&path).unwrap().set_modified(old).unwrap();
            fs::write(&replacement, successor).unwrap();
            fs::File::open(&replacement)
                .unwrap()
                .set_modified(new)
                .unwrap();
            let replace = || fs::rename(&replacement, &path).unwrap();
            assert!(pool
                .submit(Job {
                    replies: None,
                    path: path.clone(),
                    mtime: path.metadata().unwrap().mtime(),
                    trash_identity: None,
                    mime: MIME.into(),
                    trace: None,
                })
                .is_empty());

            if !run_in_flight {
                replace();
            }
            let mut job = pool.cancel_all().pop().unwrap();
            let outcome = run_with(&tables, &mut job, &exe, |argv| {
                assert!(run_in_flight, "a stale queued job reached the decoder");
                let [format, input, output, size, version] = &argv[argv.len() - 5..] else {
                    panic!("model worker argv");
                };
                let mut file = fs::File::open(view(input)).unwrap();
                assert_eq!(source::version(&file.metadata().unwrap()), *version);
                replace();
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).unwrap();
                match render(format, &bytes, size.parse().unwrap()) {
                    Ok(png) => {
                        assert!(!refuses);
                        fs::write(view(output), png).unwrap();
                        child::Ran::Succeeded
                    }
                    Err(REFUSED) if refuses => child::Ran::Failed,
                    Err(code) => panic!("unexpected worker exit {code}"),
                }
            });
            assert!(matches!(outcome, Outcome::Failed));
            let uri = thumbcache::uri_for(&path);
            assert!(!tables.cache.large_path(&uri).exists());
            assert!(!tables.cache.fail_path(&uri).exists());
        }
    }
}

#[test]
fn embedded_machine_failure_survives_geometry_fallback() {
    let corrupt = VALID_QOI.replace("xAAAAAAAAAAB", "xAAAAAAAAAAA");
    let codecs = imgthumb::Codecs::load().unwrap();

    let bytes = format!("{VALID_QOI}{corrupt}");
    let transient = |thumbnails: &[model3d::Thumbnail]| {
        let mut first = true;
        embedded(thumbnails, |bytes, kind| {
            let png = imgthumb::process_embedded(&codecs, bytes, 64, kind)?;
            if std::mem::take(&mut first) {
                return Err(DecodeError::Machine);
            }
            Ok(png)
        })
    };
    assert_eq!(
        render_with("gcode", bytes.as_bytes(), 64, transient),
        Err(MACHINE)
    );
    assert_eq!(render("gcode", corrupt.as_bytes(), 64), Err(REFUSED));

    let retried = render("gcode", bytes.as_bytes(), 64).unwrap();
    let embedded = codecs.png.decode(&retried).unwrap();
    assert_eq!((embedded.width, embedded.height), (3, 2));

    let with_motion = format!("{bytes}{MOTION}");
    let fallback = render_with("gcode", with_motion.as_bytes(), 64, transient).unwrap();
    let geometry = codecs.png.decode(&fallback).unwrap();
    assert_eq!((geometry.width, geometry.height), (64, 64));
}

const CORRUPT_JPEG: &str = "; thumbnail_JPG begin 1x1 8\n; /9j/2Q==\n; thumbnail_JPG end\n";
const VALID_QOI: &str =
    "; thumbnail_QOI begin 3x2 36\n; cW9pZgAAAAMAAAACBAD+/wAAxAAAAAAAAAAB\n; thumbnail_QOI end\n";
const MOTION: &str = "M83\nG1 Z0.2 F1200\nG1 X10 E1\nG1 Y10 E1\nG1 X0 E1\nG1 Y0 E1\n";

fn render_with_codecs(
    args: &[String],
    mut decode: impl FnMut(&[u8], ImageFormat, u32) -> Result<Vec<u8>, DecodeError>,
) -> Result<(), i32> {
    worker_result(args, |format, bytes, size| {
        render_with(format, bytes, size, |thumbnails| {
            embedded(thumbnails, |bytes, kind| decode(bytes, kind, size as u32))
        })
    })
}

#[test]
fn turbo_init_failure_leaves_no_marker_and_unchanged_jpeg_retries() {
    use crate::backend::thumbcache::Cache;
    use std::{fs, os::unix::fs::MetadataExt, sync::Arc};

    if !sandbox::available() {
        eprintln!("SKIP turbo init failure regression: sandbox tools absent");
        return;
    }
    let Some(turbo) = imgthumb::turbo::TurboLib::load(imgthumb::turbo::SONAME) else {
        eprintln!("SKIP turbo init failure regression: libturbojpeg.so.0 absent");
        return;
    };
    let dir = TestDir::new("model-turbo-init");
    let exe = worker_fixture(&dir);
    let path = dir.join("source.gcode");
    let jpeg = include_bytes!("../../crates/flea-gui/tests/fixtures/ey545-image-jpg.jpg");
    let encoded = crate::tui::graphics::base64(jpeg);
    fs::write(
        &path,
        format!(
            "; thumbnail_JPG begin 320x240 {}\n; {encoded}\n; thumbnail_JPG end\n",
            encoded.len()
        ),
    )
    .unwrap();
    let metadata = path.metadata().unwrap();
    let aliases = Arc::new(Aliases::from_str(""));
    let tables = Tables {
        specs: Arc::new(Thumbnailers::from_entries(&[], &aliases)),
        aliases,
        cache: Cache::at(dir.join("cache")),
        worker: None,
    };
    let mut job = Job {
        replies: None,
        path: path.clone(),
        mtime: metadata.mtime(),
        trash_identity: None,
        mime: MIME.into(),
        trace: None,
    };
    let mut codecs = imgthumb::Codecs::load().unwrap();
    let uri = thumbcache::uri_for(&path);
    for (lib, expected) in [(turbo.with_failed_init(), Err(MACHINE)), (turbo, Ok(()))] {
        codecs.jpeg = Some(imgthumb::JpegCodec::Turbo(lib));
        let mut ran = false;
        let outcome = run_with(&tables, &mut job, &exe, |argv| {
            ran = true;
            let result = render_with_codecs(&argv[argv.len() - 5..], |bytes, kind, size| {
                imgthumb::process_embedded(&codecs, bytes, size, kind)
            });
            assert_eq!(result, expected);
            match result {
                Ok(()) => child::Ran::Succeeded,
                Err(REFUSED) => child::Ran::Failed,
                Err(_) => child::Ran::NotStarted,
            }
        });
        assert!(ran, "the model job must reach its decoder");
        assert!(!tables.cache.fail_path(&uri).exists());
        if expected.is_ok() {
            let Outcome::Ready(dest) = outcome else {
                panic!("unchanged input should publish a thumbnail");
            };
            assert!(codecs.png.decode(&fs::read(dest).unwrap()).is_some());
        } else {
            assert!(matches!(outcome, Outcome::Failed));
            assert!(!tables.cache.large_path(&uri).exists());
        }
    }
    assert_eq!(
        source::version(&path.metadata().unwrap()),
        source::version(&metadata)
    );
}

fn jpeg62_model(
    gcode: &str,
    fail_qoi: bool,
    check: impl FnOnce(Result<(), i32>, &[u8], imgthumb::pngio::PngLib),
) {
    use std::fs;

    let Some(jpeg) = imgthumb::jpeglib::JpegLib::load(imgthumb::jpeglib::SONAME) else {
        eprintln!("SKIP JPEG62 model regression: libjpeg.so.62 absent");
        return;
    };
    let mut codecs = imgthumb::Codecs::load().unwrap();
    codecs.jpeg = Some(imgthumb::JpegCodec::Jpeg62(jpeg));
    let dir = TestDir::new("model-jpeg62");
    let input = dir.join("source.gcode");
    let output = dir.join("output.png");
    fs::write(&input, gcode).unwrap();
    fs::File::create(&output).unwrap();
    let args = [
        "gcode".into(),
        input.exact_text().into_owned(),
        output.exact_text().into_owned(),
        "64".into(),
        source::version(&input.metadata().unwrap()),
    ];
    let mut jpeg_attempts = 0;
    let result = render_with_codecs(&args, |bytes, kind, size| {
        if fail_qoi && kind == ImageFormat::Qoi {
            return Err(DecodeError::Machine);
        }
        assert_eq!(kind, ImageFormat::Jpeg);
        jpeg_attempts += 1;
        let result = imgthumb::process_embedded(&codecs, bytes, size, kind);
        assert!(matches!(result, Err(DecodeError::Refused)));
        result
    });
    assert_eq!(jpeg_attempts, 1);
    check(result, &fs::read(output).unwrap(), codecs.png);
}

#[test]
fn corrupt_jpeg62_without_motion_is_refused() {
    jpeg62_model(CORRUPT_JPEG, false, |result, output, _| {
        assert_eq!(result, Err(REFUSED));
        assert!(output.is_empty());
    });
}

#[test]
fn corrupt_jpeg62_with_motion_renders_geometry() {
    jpeg62_model(
        &format!("{CORRUPT_JPEG}{MOTION}"),
        false,
        |result, output, png| {
            assert_eq!(result, Ok(()));
            let image = png.decode(output).unwrap();
            assert_eq!((image.width, image.height), (64, 64));
        },
    );
}

#[test]
fn corrupt_jpeg62_preserves_an_earlier_machine_failure() {
    jpeg62_model(
        &format!("{VALID_QOI}{CORRUPT_JPEG}"),
        true,
        |result, output, _| {
            assert_eq!(result, Err(MACHINE));
            assert!(output.is_empty());
        },
    );
}
