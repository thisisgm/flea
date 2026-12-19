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

#[test]
fn queued_and_running_model_jobs_discard_replaced_sources() {
    use crate::backend::{testdir::TestDir, thumbcache::Cache, thumbs::Pool};
    use std::{fs, os::unix::fs::MetadataExt, sync::Arc, time::SystemTime};

    let dir = TestDir::new("thumb-model-version");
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
            let outcome = run_with(&tables, &mut job, |argv| {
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
    let valid = "; thumbnail_QOI begin 3x2 36\n; cW9pZgAAAAMAAAACBAD+/wAAxAAAAAAAAAAB\n; thumbnail_QOI end\n";
    let corrupt = valid.replace("xAAAAAAAAAAB", "xAAAAAAAAAAA");
    let motion = "M83\nG1 Z0.2 F1200\nG1 X10 E1\nG1 Y10 E1\nG1 X0 E1\nG1 Y0 E1\n";
    let codecs = imgthumb::Codecs::load().unwrap();

    let bytes = format!("{valid}{corrupt}");
    let transient = |thumbnails: &[model3d::Thumbnail]| {
        let mut first = true;
        embedded(thumbnails, |bytes, kind| {
            let png = imgthumb::process_bytes(&codecs, bytes, 64, kind)?;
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

    let with_motion = format!("{bytes}{motion}");
    let fallback = render_with("gcode", with_motion.as_bytes(), 64, transient).unwrap();
    let geometry = codecs.png.decode(&fallback).unwrap();
    assert_eq!((geometry.width, geometry.height), (64, 64));
}
