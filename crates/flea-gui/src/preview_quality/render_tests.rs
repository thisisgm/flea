use super::*;
use crate::preview_quality::{tests::Root, Retention};
use std::os::unix::ffi::OsStrExt;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize},
    Mutex,
};

fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([20, 80, 160, 255]));
    let mut bytes = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    )
    .unwrap();
    bytes
}

fn test_request(path: std::path::PathBuf) -> Request {
    Request {
        path,
        size: (64, 64),
        version: (1, 1),
        retention: Retention::Shared,
        current: Arc::new(AtomicBool::new(true)),
        seed: Arc::new(Mutex::new(None)),
        after_render: None,
    }
}

#[test]
fn video_and_raw_files_skip_photo_jail_and_use_helper() {
    let root = Root::new();
    let mp4 = root.0.join("clip.mp4");
    let mkv = root.0.join("movie.mkv");
    let raw = root.0.join("shot.cr2");
    std::fs::write(&mp4, b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isommp41").unwrap();
    std::fs::write(&mkv, b"\x1a\x45\xdf\xa3\x9f\x42\x86\x81\x01matroska").unwrap();
    // Canon CR2 begins with a TIFF header; RAW names must still bypass the photo jail.
    std::fs::write(&raw, b"II*\x00\x10\x00\x00\x00CR\x02\x00").unwrap();
    let helper_png = png_bytes(32, 24);

    for path in [mp4, mkv, raw] {
        let jail_calls = AtomicUsize::new(0);
        let helper_calls = AtomicUsize::new(0);
        let req = test_request(path.clone());
        let image = run_with(
            &req,
            |_, _, _, _| {
                jail_calls.fetch_add(1, Ordering::SeqCst);
                Err(quick_look_overlay::RasterRefusal::Unreadable)
            },
            |_| {
                helper_calls.fetch_add(1, Ordering::SeqCst);
                Ok(helper_png.clone())
            },
        )
        .expect("helper thumbnail should succeed");
        assert_eq!(
            jail_calls.load(Ordering::SeqCst),
            0,
            "photo jail must not be called for {}",
            path.display()
        );
        assert_eq!(helper_calls.load(Ordering::SeqCst), 1);
        assert_eq!(image.size(0).width.0, 32);
    }
}

#[test]
fn raster_images_still_use_photo_jail_without_calling_helper() {
    let root = Root::new();
    let png = root.0.join("photo.png");
    let no_ext = root.0.join("unnamed");
    let bytes = png_bytes(16, 16);
    std::fs::write(&png, &bytes).unwrap();
    std::fs::write(&no_ext, &bytes).unwrap();
    let expected = Arc::new(RenderImage::from_bgra(16, 16, vec![255; 16 * 16 * 4]).unwrap());

    for path in [png, no_ext] {
        let jail_calls = AtomicUsize::new(0);
        let helper_calls = AtomicUsize::new(0);
        let req = test_request(path.clone());
        let image = run_with(
            &req,
            |_, _, _, _| {
                jail_calls.fetch_add(1, Ordering::SeqCst);
                Ok(expected.clone())
            },
            |_| {
                helper_calls.fetch_add(1, Ordering::SeqCst);
                Err(())
            },
        )
        .expect("jail decode should succeed");
        assert_eq!(
            jail_calls.load(Ordering::SeqCst),
            1,
            "photo jail must be called for {}",
            path.display()
        );
        assert_eq!(helper_calls.load(Ordering::SeqCst), 0);
        assert!(Arc::ptr_eq(&image, &expected));
    }
}

#[test]
fn can_jail_decode_handles_exact_bytenames_and_non_regular_files() {
    let root = Root::new();
    let dir = root.0.join("folder");
    std::fs::create_dir(&dir).unwrap();
    assert!(!can_jail_decode(&dir, "folder"));

    let fifo = root.0.join("pipe.png");
    let mkfifo = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(mkfifo.success());
    assert!(!can_jail_decode(&fifo, "pipe.png"));

    let raw_png_name = std::ffi::OsStr::from_bytes(b"pic\xff.png");
    std::fs::write(root.0.join(raw_png_name), png_bytes(4, 4)).unwrap();
    let encoded_png = root
        .0
        .join(flea::bytename::name_text(b"pic\xff.png").as_ref());
    let png_label = encoded_png.file_name().unwrap().to_str().unwrap();
    assert!(can_jail_decode(&encoded_png, png_label));

    let raw_mp4_name = std::ffi::OsStr::from_bytes(b"vid\xff.mp4");
    std::fs::write(
        root.0.join(raw_mp4_name),
        b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isommp41",
    )
    .unwrap();
    let encoded_mp4 = root
        .0
        .join(flea::bytename::name_text(b"vid\xff.mp4").as_ref());
    let mp4_label = encoded_mp4.file_name().unwrap().to_str().unwrap();
    assert!(!can_jail_decode(&encoded_mp4, mp4_label));
}
