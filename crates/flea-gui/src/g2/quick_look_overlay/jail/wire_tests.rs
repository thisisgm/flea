//! The worker's request and its pixel layout: what the window sends, and every answer it refuses before copying.
use super::wire::{layout, parse_request, read, request, views, write_pixels, Mode, MAX_FRAMES};
use gpui::RenderImage;
use image::{Delay, Frame, RgbaImage};
use std::fs::File;
use std::io::Write;

struct Dir(std::path::PathBuf);
impl Dir {
    fn new() -> Self {
        let made = std::process::Command::new("mktemp")
            .arg("-d")
            .arg(std::env::temp_dir().join("flea-jail-wire.XXXXXXXX"))
            .output()
            .unwrap();
        let root = std::path::PathBuf::from(String::from_utf8(made.stdout).unwrap().trim());
        assert!(root.is_absolute() && root.starts_with(std::env::temp_dir()));
        std::fs::write(root.join(".flea-test-sandbox"), "S01").unwrap();
        Self(root)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        if self.0.join(".flea-test-sandbox").is_file() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn picture(frames: &[(u32, u32, u32)]) -> RenderImage {
    RenderImage::new(
        frames
            .iter()
            .map(|&(w, h, ms)| {
                let pixels =
                    RgbaImage::from_fn(w, h, |x, y| image::Rgba([x as u8, y as u8, 7, 255]));
                Frame::from_parts(pixels, 0, 0, Delay::from_numer_denom_ms(ms, 1))
            })
            .collect::<Vec<_>>(),
    )
}

// The bytes the worker would put in its memfd, written to a plain file the reader opens.
fn answer(dir: &Dir, bytes: &[u8]) -> File {
    let path = dir.0.join("answer");
    File::create(&path).unwrap().write_all(bytes).unwrap();
    File::open(path).unwrap()
}

fn written(image: &RenderImage) -> Vec<u8> {
    let mut bytes = layout(&views(image).unwrap()).unwrap();
    for index in 0..image.frame_count() {
        bytes.extend_from_slice(image.as_bytes(index).unwrap());
    }
    bytes
}

#[test]
fn a_request_round_trips_and_a_malformed_one_starts_nothing() {
    let modes = [
        Mode::First,
        Mode::Sharp,
        Mode::Vector,
        Mode::CompressedVector,
        Mode::Heif,
        Mode::Picture,
        Mode::Prefetch,
        Mode::Dxf,
    ];
    for mode in modes {
        assert_eq!(
            parse_request(&request(mode, (640, 480))),
            Some((mode, (640, 480)))
        );
    }
    assert_eq!(
        request(Mode::Heif, (640, 480)),
        [4, 128, 2, 0, 0, 224, 1, 0, 0]
    );
    let mut unknown = request(Mode::First, (10, 10));
    unknown[0] = modes.len() as u8;
    assert_eq!(parse_request(&unknown), None, "the first invalid mode");
    unknown[0] = u8::MAX;
    assert_eq!(parse_request(&unknown), None, "an unknown mode");
    assert_eq!(
        parse_request(&request(Mode::First, (0, 10))),
        None,
        "an empty side"
    );
    assert_eq!(
        parse_request(&request(Mode::First, (100_000, 10))),
        None,
        "a side past the raster bound"
    );
    assert_eq!(
        parse_request(&request(Mode::First, (10, 10))[..8]),
        None,
        "a short request"
    );
}

#[test]
fn an_answer_reads_back_frame_for_frame() {
    let dir = Dir::new();
    let image = picture(&[(4, 3, 40), (4, 3, 90)]);
    let back = read(&answer(&dir, &written(&image)), (4, 3)).expect("a well formed answer");
    assert_eq!(back.frame_count(), 2);
    for index in 0..2 {
        assert_eq!(back.size(index), image.size(index));
        assert_eq!(back.as_bytes(index), image.as_bytes(index));
        assert_eq!(back.delay(index), image.delay(index));
    }
}

#[test]
fn a_large_answer_crosses_in_pieces_byte_for_byte() {
    let dir = Dir::new();
    // Frames that cut across one-MiB pieces unevenly, spread over every copier, with a one-pixel frame between them.
    let image = picture(&[(1000, 700, 40), (1, 1, 50), (999, 701, 60), (1000, 700, 70)]);
    let path = dir.0.join("answer");
    let file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    let frames = views(&image).unwrap();
    let head = layout(&frames).unwrap();
    (&file).write_all(&head).unwrap();
    write_pixels(&file, &frames, head.len() as u64).expect("the pixels are written");
    assert_eq!(std::fs::read(&path).unwrap(), written(&image));
    let back = read(&file, (1000, 701)).expect("a well formed answer");
    assert_eq!(back.frame_count(), image.frame_count());
    for index in 0..image.frame_count() {
        assert_eq!(back.size(index), image.size(index));
        assert_eq!(back.as_bytes(index), image.as_bytes(index));
    }
}

#[test]
fn an_answer_the_worker_could_not_honestly_make_is_refused() {
    let dir = Dir::new();
    let good = written(&picture(&[(4, 3, 0)]));
    let refused = |bytes: &[u8], target: (u32, u32)| read(&answer(&dir, bytes), target).is_none();
    assert!(refused(&good, (3, 3)), "a frame wider than the request");
    assert!(refused(&good[..good.len() - 1], (4, 3)), "a short memfd");
    let mut long = good.clone();
    long.push(0);
    assert!(refused(&long, (4, 3)), "a memfd longer than its frames");
    let mut magic = good.clone();
    magic[0] = b'X';
    assert!(refused(&magic, (4, 3)), "another layout");
    let mut many = good.clone();
    many[4..8].copy_from_slice(&(MAX_FRAMES as u32 + 1).to_le_bytes());
    assert!(
        refused(&many, (4, 3)),
        "more frames than any answer carries"
    );
    let mut empty = good;
    empty[8..12].copy_from_slice(&0u32.to_le_bytes());
    assert!(refused(&empty, (4, 3)), "a frame with no width");
}
