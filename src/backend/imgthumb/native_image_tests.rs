// JPEG, PNG and camera RAW with no installed thumbnailer: listing, dispatch to the native decoder, and specialist precedence.
use super::tests::runtime_for_test_in;
use super::*;
use crate::backend::imgthumb::{process_bytes, Codecs};
use crate::backend::jail::{AtomicSandboxPid, Jailed};
use crate::backend::rawtiff::tests::{pair, Tb};
use crate::backend::thumbcache::{png_text, Cache};
use crate::backend::thumbs::run_one_in;
use crate::backend::workerlink::WorkerLink;
use crate::backend::{aliases::Aliases, mime::Db, thumbspec::Thumbnailers};
use crate::fdpass;
use flea::forkjail::SUCCEEDED;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

const JPEG: &[u8] = include_bytes!("../../../crates/flea-gui/tests/fixtures/ey545-image-jpg.jpg");
const RAWS: [&str; 4] = ["cr2", "nef", "arw", "dng"];
const PIXEL: [u8; 4] = [12, 34, 56, 255];

// The format byte and the input bytes one request carried.
type Served = (u8, Vec<u8>);

fn one_pixel_png() -> Vec<u8> {
    let codecs = Codecs::load().unwrap();
    codecs.png.encode(&PIXEL, 1, 1, 4).unwrap()
}

// A little-endian TIFF whose IFD0 points at the given JPEG, the shape a camera RAW stores its preview in.
fn raw_holding(jpeg: &[u8]) -> Vec<u8> {
    let mut tiff = Tb::new(true);
    let at = tiff.blob(jpeg);
    let ifd0 = tiff.ifd(pair(at, jpeg.len()), 0);
    tiff.set_ifd0(ifd0);
    tiff.b
}

fn entry(exec: &str, mimes: &str) -> (String, String) {
    (
        format!("{mimes}.thumbnailer"),
        format!("[Thumbnailer Entry]\nExec={exec}\nMimeType={mimes};\n"),
    )
}

fn job(path: &Path) -> Job {
    let mime = Db::from_str("50:image/jpeg:*.jpg\n50:image/jpeg:*.jpeg\n50:image/png:*.png\n");
    let name = path.file_name().unwrap().to_str().unwrap();
    let aliases = Aliases::from_str("");
    let bare = Thumbnailers::from_entries(&[], &aliases);
    let mime = bare.listing_mime(name, mime.lookup(name), &aliases);
    Job {
        replies: None,
        path: path.to_path_buf(),
        mtime: path.metadata().unwrap().mtime(),
        trash_identity: None,
        mime: mime.expect("a listed photo").to_string(),
        trace: None,
    }
}

// A worker stand-in that hands back what each request carried and publishes one pixel; before_reply runs mid-decode.
fn tables_with_worker(
    runtime: &Path,
    jobs: usize,
    before_reply: impl Fn() + Send + 'static,
) -> (Tables, JoinHandle<Vec<Served>>) {
    let aliases = Arc::new(Aliases::from_str(""));
    let (mine, theirs) = fdpass::pair().unwrap();
    let jailed = Jailed {
        child: Command::new("sleep").arg("30").spawn().unwrap(),
        sandbox_pid: Arc::new(AtomicSandboxPid::empty_status()),
    };
    let link = ImageWorkerLink::with_running_and_spawner(jailed, mine, None);
    let tables = Tables {
        specs: Arc::new(Thumbnailers::from_entries(&[], &aliases)),
        aliases,
        cache: Cache::at(runtime.join("cache")),
        worker: Some(WorkerLink::with_image_for_test(link)),
    };
    let pack = rawthumb::pack_bgra_and_png(&PIXEL, 1, 1, 4, &one_pixel_png()).unwrap();
    let served = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..jobs {
            let request = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
            let mut fds = request.fds.into_iter();
            let mut bytes = Vec::new();
            File::from(fds.next().unwrap())
                .read_to_end(&mut bytes)
                .unwrap();
            before_reply();
            File::from(fds.next().unwrap()).write_all(&pack).unwrap();
            fdpass::send_byte(&fds.next().unwrap(), SUCCEEDED).unwrap();
            seen.push((request.payload[4], bytes));
        }
        seen
    });
    (tables, served)
}

#[test]
fn photos_are_listed_with_an_empty_thumbnailer_table() {
    let aliases =
        Aliases::from_str("image/pjpeg image/jpeg\nimage/x-panasonic-raw2 image/x-panasonic-rw2\n");
    let bare = Thumbnailers::from_entries(&[], &aliases);
    for (name, mime, format) in [
        ("photo.jpg", "image/jpeg", ImageFormat::Jpeg),
        ("photo.JPEG", "image/jpeg", ImageFormat::Jpeg),
        ("photo.jpe", "image/jpeg", ImageFormat::Jpeg),
        ("photo.png", "image/png", ImageFormat::Png),
    ] {
        for declared in [Some(mime), None] {
            assert_eq!(bare.listing_mime(name, declared, &aliases), Some(mime));
        }
        assert_eq!(fallback_format(mime), Some(format), "{name}");
    }
    let declared = Some("image/pjpeg");
    assert_eq!(bare.listing_mime("a.jpg", declared, &aliases), declared);

    for (suffix, mime) in flea::rawname::FORMATS {
        let expected = (suffix != "iiq").then_some(mime);
        let name = format!("photo.{suffix}");
        assert_eq!(bare.listing_mime(&name, Some(mime), &aliases), expected);
    }
    let declared = Some("image/x-panasonic-raw2");
    assert_eq!(bare.listing_mime("a.rw2", declared, &aliases), declared);
    let unknown = Some("image/x-not-camera-raw");
    assert_eq!(bare.listing_mime("a.bin", unknown, &aliases), None);
}

#[test]
fn installed_thumbnailers_keep_precedence_over_the_native_photo_routes() {
    let aliases = Aliases::from_str("");
    let specs = Thumbnailers::from_entries(
        &[
            entry("/bin/sh jpeg %i %o", "image/jpeg"),
            entry("/bin/sh png %i %o", "image/png"),
            entry("/bin/sh nef %i %o", "image/x-nikon-nef"),
            entry("/bin/sh tiff %i %o", "image/tiff"),
        ],
        &aliases,
    );
    for (name, mime, program) in [
        ("photo.jpg", "image/jpeg", "jpeg"),
        ("photo.png", "image/png", "png"),
        ("photo.nef", "image/x-nikon-nef", "nef"),
        ("photo.cr2", "image/x-canon-cr2", "jpeg"),
        ("photo.iiq", IIQ_MIME, "tiff"),
    ] {
        assert_eq!(specs.listing_mime(name, Some(mime), &aliases), Some(mime));
        // run_one_in takes the native fallback only when for_mime finds nothing.
        let spec = specs.for_mime(mime, &aliases).expect(name);
        assert_eq!(spec.exec[1], program, "{name}");
    }
}

#[test]
fn photos_without_a_thumbnailer_reach_the_native_decoder() {
    let Some(runtime) = runtime_for_test_in(
        module_path!(),
        "photos_without_a_thumbnailer_reach_the_native_decoder",
    ) else {
        return;
    };
    let png = one_pixel_png();
    let raw = raw_holding(JPEG);
    let mut cases: Vec<(PathBuf, ImageFormat, &[u8])> = Vec::new();
    for (extension, bytes, format, decoded) in [
        ("jpg", JPEG, ImageFormat::Jpeg, JPEG),
        ("jpeg", JPEG, ImageFormat::Jpeg, JPEG),
        ("png", &png, ImageFormat::Png, &png),
    ]
    .into_iter()
    .chain(RAWS.map(|raw_type| (raw_type, &raw[..], ImageFormat::Jpeg, JPEG)))
    {
        let path = runtime.join(format!("photo.{extension}"));
        fs::write(&path, bytes).unwrap();
        cases.push((path, format, decoded));
    }
    let (tables, served) = tables_with_worker(&runtime, cases.len(), || {});
    let raw_dir = runtime.join("raw");
    for (path, ..) in &cases {
        let mut job = job(path);
        let Outcome::Ready(out) = run_one_in(&tables, &mut job, &raw_dir) else {
            panic!("no thumbnail for {}", path.display());
        };
        // A RAW is cached under its own URI, never under its extracted copy's.
        let uri = uri_for(path);
        assert_eq!(out, tables.cache.large_path(&uri));
        let published = fs::read(out).unwrap();
        assert_eq!(png_text(&published, "Thumb::URI"), Some(uri));
        let mtime = Some(job.mtime.to_string());
        assert_eq!(png_text(&published, "Thumb::MTime"), mtime);
    }
    let codecs = Codecs::load().unwrap();
    for ((path, format, decoded), (wire, bytes)) in cases.iter().zip(served.join().unwrap()) {
        assert_eq!(wire, format.as_byte() | RAW_PACK_FLAG, "{}", path.display());
        assert!(bytes == *decoded, "wrong input for {}", path.display());
        if *format == ImageFormat::Png || codecs.jpeg.is_some() {
            assert!(process_bytes(&codecs, &bytes, THUMB_SIZE, *format).is_ok());
        }
    }
}

#[test]
fn a_raw_without_a_preview_or_replaced_mid_decode_publishes_nothing() {
    let Some(runtime) = runtime_for_test_in(
        module_path!(),
        "a_raw_without_a_preview_or_replaced_mid_decode_publishes_nothing",
    ) else {
        return;
    };
    let bare = runtime.join("bare.cr2");
    fs::write(&bare, b"II*\0\x08\0\0\0\0\0\0\0\0\0").unwrap();
    let replaced = runtime.join("replaced.cr2");
    fs::write(&replaced, raw_holding(JPEG)).unwrap();
    let next = runtime.join("next.cr2");
    fs::write(&next, raw_holding(JPEG)).unwrap();
    let later = SystemTime::now() + Duration::from_secs(60);
    File::open(&next).unwrap().set_modified(later).unwrap();

    let target = replaced.clone();
    let (tables, served) = tables_with_worker(&runtime, 1, move || {
        fs::rename(&next, &target).unwrap();
    });
    for path in [&bare, &replaced] {
        let outcome = run_one_in(&tables, &mut job(path), &runtime.join("raw"));
        assert!(matches!(outcome, Outcome::Failed), "{}", path.display());
        let uri = uri_for(path);
        assert!(!tables.cache.large_path(&uri).exists());
        assert!(!tables.cache.fail_path(&uri).exists());
    }
    assert_eq!(served.join().unwrap().len(), 1);
}
