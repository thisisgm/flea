//! The preview worker for real: the built flea-gui run inside bubblewrap decodes every picture kind, and the window side loads no decoder.
use super::child::run_child;
use flea_gui::g2::quick_look_overlay::jail::{self, Mode};
use flea_gui::g2::quick_look_overlay::RasterRefusal;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "g2_pv1_jail/elf.rs"]
mod elf;
#[path = "g2_pv1_jail/lazy.rs"]
mod lazy;
#[path = "g2_pv1_jail/sandbox.rs"]
pub(super) mod sandbox;

use sandbox::{capable, Dir};

/// Libraries that parse file content; none of them may be mapped into, or linked by, the window process.
pub const DECODERS: &[&str] = &[
    "libheif",
    "libde265",
    "libdav1d",
    "libaom",
    "libgdk_pixbuf",
    "libglycin",
    "libjpeg",
    "libturbojpeg",
    "libpng",
    "libtiff",
    "libwebp",
    "libjxl",
    "librsvg",
    "libraw",
];

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn decoded(path: &Path, target: (u32, u32), mode: Mode) -> Result<Vec<(u32, u32)>, RasterRefusal> {
    let image = jail::decode(path, target, mode, &|| true)?;
    Ok((0..image.frame_count())
        .map(|index| {
            let size = image.size(index);
            (size.width.0 as u32, size.height.0 as u32)
        })
        .collect())
}

// Sample: 7f3a1c000000-7f3a1c021000 r--p 00000000 103:02 1311 /usr/lib/libpng16.so.16.44.0
fn mapped_decoders() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_to_string("/proc/self/maps")
        .unwrap()
        .lines()
        .filter_map(|line| line.split_whitespace().nth(5))
        .filter_map(|path| Path::new(path).file_name().and_then(|n| n.to_str()))
        .filter(|name| is_decoder(name))
        .map(String::from)
        .collect();
    names.sort();
    names.dedup();
    names
}

// A plain prefix, because sonames carry a version in the stem: libpng16.so.16, libraw_r.so.23.
fn is_decoder(name: &str) -> bool {
    DECODERS.iter().any(|library| name.starts_with(library))
}

#[test]
fn every_picture_kind_decodes_in_the_worker_and_no_decoder_maps_here() {
    if !capable() {
        return;
    }
    run_child("g2_pv1_jail::worker_decoders_child", |_| {})
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
#[ignore = "run in a process whose decoder mappings belong only to this test"]
fn worker_decoders_child() {
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    // libfreetype links libpng16 for colour glyphs, so the font stack may map it before any picture; none may join it.
    let before = mapped_decoders();
    assert!(
        before.iter().all(|name| name.starts_with("libpng")),
        "decoders mapped before any picture: {before:?}"
    );
    let dir = Dir::new();
    let png = dir.path("photo.png");
    image::RgbaImage::from_fn(900, 600, |x, y| image::Rgba([x as u8, y as u8, 90, 200]))
        .save(&png)
        .unwrap();
    let jpeg = dir.path("photo.jpg");
    image::RgbImage::from_fn(1600, 1200, |x, y| {
        image::Rgb([(x / 7) as u8, (y / 5) as u8, 40])
    })
    .save(&jpeg)
    .unwrap();
    let gif = dir.path("moving.gif");
    sandbox::animated_gif(&gif);
    let renamed = dir.path("moving.png");
    std::fs::copy(&gif, &renamed).unwrap();
    let sent = jail::sent_here();
    assert_eq!(
        decoded(&renamed, (20, 20), Mode::Prefetch),
        Err(RasterRefusal::Unreadable)
    );
    assert_eq!(
        jail::sent_here() - sent,
        1,
        "the worker refused the speculative GIF"
    );
    let fixtures = |name: &str| repo("src/backend/imageformats_fixtures").join(name);
    let cases: Vec<(PathBuf, Mode, (u32, u32), usize)> = vec![
        (png.clone(), Mode::First, (300, 200), 1),
        (png.clone(), Mode::Prefetch, (300, 200), 1),
        (png, Mode::Sharp, (300, 200), 1),
        (jpeg.clone(), Mode::First, (400, 300), 1),
        (jpeg, Mode::Sharp, (400, 300), 1),
        // An animation's first picture is its lead frame; the full answer carries every frame.
        (gif.clone(), Mode::First, (20, 20), 1),
        (gif, Mode::Sharp, (20, 20), 3),
        (fixtures("image-svg.svg"), Mode::Vector, (64, 64), 1),
        (
            fixtures("image-svgz.svgz"),
            Mode::CompressedVector,
            (64, 64),
            1,
        ),
        (fixtures("image-tiff.tiff"), Mode::Picture, (16, 16), 1),
        (fixtures("image-ico.ico"), Mode::Picture, (16, 16), 1),
    ];
    for (path, mode, target, frames) in cases {
        let sent = jail::sent_here();
        let sizes = decoded(&path, target, mode)
            .unwrap_or_else(|refusal| panic!("{} ({mode:?}): {refusal:?}", path.display()));
        assert_eq!(
            jail::sent_here() - sent,
            1,
            "{} ({mode:?}) went to the worker",
            path.display()
        );
        assert_eq!(sizes.len(), frames, "{} ({mode:?}) frames", path.display());
        assert!(
            sizes
                .iter()
                .all(|&(w, h)| w <= target.0 && h <= target.1 && w > 0 && h > 0),
            "{}: {sizes:?}",
            path.display()
        );
    }
    // The 900x600 PNG and the 1600x1200 JPEG fill their requests exactly, as the card asks.
    assert_eq!(
        decoded(&dir.path("photo.png"), (300, 200), Mode::First),
        Ok(vec![(300, 200)])
    );
    assert_eq!(
        decoded(&dir.path("photo.jpg"), (400, 300), Mode::First),
        Ok(vec![(400, 300)])
    );
    let avif = decoded(&fixtures("image-avif.avif"), (16, 16), Mode::Heif);
    assert_eq!(
        mapped_decoders(),
        before,
        "a decoder library was mapped into this process by a decode"
    );
    // The presence probe opens libheif here, so it runs after the maps are read.
    if flea_gui::g2::quick_look_overlay::decode::heif_present(
        flea_gui::g2::quick_look_overlay::decode::LIBHEIF,
    ) {
        assert!(avif.is_ok(), "AVIF through libheif in the worker: {avif:?}");
    }
}

#[test]
fn a_file_past_its_bound_is_too_large_and_a_broken_one_unreadable() {
    if !capable() {
        return;
    }
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    let dir = Dir::new();
    let big = dir.path("big.svg");
    std::fs::write(&big, vec![b' '; 5 * 1024 * 1024]).unwrap();
    assert_eq!(
        decoded(&big, (64, 64), Mode::Vector),
        Err(RasterRefusal::TooLarge)
    );
    let broken = dir.path("broken.png");
    std::fs::write(&broken, b"\x89PNG\r\n\x1a\nnot really").unwrap();
    assert_eq!(
        decoded(&broken, (64, 64), Mode::First),
        Err(RasterRefusal::Unreadable)
    );
}

#[test]
fn an_animation_crosses_in_chunks_frame_for_frame() {
    if !capable() {
        return;
    }
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    let dir = Dir::new();
    let gif = dir.path("long.gif");
    // Twenty 400x400 frames hold about 12.8 MB of pixels, so the answer crosses in several chunks.
    let frames = (0..20u32).map(|i| {
        let pixels = image::RgbaImage::from_fn(400, 400, |x, y| {
            image::Rgba([(x + i) as u8, (y * i) as u8, (i * 12) as u8, 255])
        });
        image::Frame::from_parts(
            pixels,
            0,
            0,
            image::Delay::from_numer_denom_ms(40 + i * 10, 1),
        )
    });
    image::codecs::gif::GifEncoder::new_with_speed(std::fs::File::create(&gif).unwrap(), 30)
        .encode_frames(frames)
        .unwrap();
    let sharp = jail::decode(&gif, (400, 400), Mode::Sharp, &|| true).unwrap();
    let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(()));
    let file = std::fs::File::open(&gif).unwrap();
    let here = jail::worker::decode_open(file, Mode::Sharp, (400, 400), &renderer).unwrap();
    assert_eq!(sharp.frame_count(), 20);
    assert_eq!(sharp.frame_count(), here.frame_count());
    for index in 0..here.frame_count() {
        assert_eq!(sharp.size(index), here.size(index), "frame {index} size");
        assert_eq!(sharp.delay(index), here.delay(index), "frame {index} delay");
        assert!(
            sharp.as_bytes(index) == here.as_bytes(index),
            "frame {index} pixels"
        );
    }
}

#[test]
fn a_still_webp_decodes_in_the_worker_after_the_animation_probe() {
    if !capable() {
        return;
    }
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    let dir = Dir::new();
    let webp = dir.path("still.webp");
    image::RgbaImage::from_pixel(4, 3, image::Rgba([10, 20, 30, 255]))
        .save(&webp)
        .unwrap();
    let pixels = [30, 20, 10, 255].repeat(12);

    for mode in [Mode::Sharp, Mode::First] {
        let sent = jail::sent_here();
        let answer = jail::decode(&webp, (4, 3), mode, &|| true);
        assert_eq!(jail::sent_here() - sent, 1, "{mode:?} reached the worker");
        let image = answer.expect("worker should decode the still WebP");
        assert_eq!(image.frame_count(), 1);
        assert_eq!(image.as_bytes(0), Some(pixels.as_slice()));
    }
}

#[test]
fn a_decode_nobody_wants_any_more_returns_at_once() {
    if !capable() {
        return;
    }
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    let dir = Dir::new();
    let png = dir.path("large.png");
    {
        use image::ImageEncoder;
        let img = image::RgbImage::from_fn(6000, 4000, |x, y| {
            image::Rgb([(x ^ y) as u8, x as u8, y as u8])
        });
        let file = std::io::BufWriter::new(std::fs::File::create(&png).unwrap());
        image::codecs::png::PngEncoder::new_with_quality(
            file,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::NoFilter,
        )
        .write_image(img.as_raw(), 6000, 4000, image::ExtendedColorType::Rgb8)
        .unwrap();
    }
    // A started worker first, so the timed decode measures the cancel and not the worker's start.
    assert!(decoded(&png, (20, 15), Mode::First).is_ok());
    let wanted_for = Duration::from_millis(30);
    let sent = jail::sent_here();
    let asked = Instant::now();
    let answer = jail::decode(&png, (600, 400), Mode::Sharp, &|| {
        asked.elapsed() < wanted_for
    });
    // Sent, refused only once it stopped being wanted, and abandoned without the decode finishing.
    assert_eq!(jail::sent_here() - sent, 1, "the job reached the worker");
    assert_eq!(answer.err(), Some(RasterRefusal::Unreadable));
    assert!(
        asked.elapsed() >= wanted_for,
        "refused before it was abandoned"
    );
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "a superseded decode waited {:?}",
        asked.elapsed()
    );
}

#[test]
fn a_final_answer_answers_its_repeat_and_nothing_else_does() {
    if !capable() {
        return;
    }
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    let dir = Dir::new();
    let gif = dir.path("moving.gif");
    sandbox::animated_gif(&gif);
    let png = dir.path("still.png");
    image::RgbaImage::from_pixel(40, 30, image::Rgba([10, 20, 30, 255]))
        .save(&png)
        .unwrap();
    let decode = |path: &Path, target, mode| jail::decode(path, target, mode, &|| true).unwrap();
    // An animation's lead and its full detail are one decode, so the sharp request takes the rest and sends no job.
    let sent = jail::sent_here();
    let first = decode(&gif, (40, 40), Mode::First);
    let sharp = decode(&gif, (40, 40), Mode::Sharp);
    assert_eq!(
        jail::sent_here() - sent,
        1,
        "the sharp request took the rest of the first decode"
    );
    assert_ne!(
        first.id, sharp.id,
        "the lead and the animation are two images"
    );
    assert_eq!((first.frame_count(), sharp.frame_count()), (1, 3));
    assert_eq!(
        first.as_bytes(0),
        sharp.as_bytes(0),
        "the lead is frame one"
    );
    assert_eq!(first.size(0), sharp.size(0));
    // A repeat of the sharp request is a copy of the final answer.
    let again = decode(&gif, (40, 40), Mode::Sharp);
    assert_eq!(jail::sent_here() - sent, 1, "the repeat reused the answer");
    assert_ne!(
        again.id, sharp.id,
        "the reuse is a copy with its own atlas entry"
    );
    for index in 0..sharp.frame_count() {
        assert_eq!(again.as_bytes(index), sharp.as_bytes(index));
        assert_eq!(again.delay(index), sharp.delay(index));
    }
    // A host-decoded picture asked for twice at one size is one decode too, and another size decodes.
    let svg = dir.path("shape.svg");
    std::fs::write(
        &svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="20" height="40" fill="red"/></svg>"#,
    )
    .unwrap();
    let sent = jail::sent_here();
    let once = decode(&svg, (40, 40), Mode::Vector);
    let again = decode(&svg, (40, 40), Mode::Vector);
    assert_eq!(jail::sent_here() - sent, 1, "the repeat reused the answer");
    assert_ne!(once.id, again.id, "the reuse is a copy");
    assert_eq!(once.as_bytes(0), again.as_bytes(0));
    decode(&svg, (20, 20), Mode::Vector);
    assert_eq!(jail::sent_here() - sent, 2, "another size decoded");
    // A first picture the window let go, another size, a rewritten file and a PNG each decode again.
    let cases = [
        (&gif, (40, 40), (40, 40), "dropped"),
        (&gif, (40, 40), (20, 20), "another size"),
        (&gif, (40, 40), (40, 40), "rewritten"),
        (&png, (40, 30), (40, 30), "png"),
    ];
    for (path, asked, refined, case) in cases {
        let sent = jail::sent_here();
        let first = decode(path, asked, Mode::First);
        match case {
            "dropped" => drop(first),
            "rewritten" => sandbox::animated_gif(path),
            _ => {}
        }
        decode(path, refined, Mode::Sharp);
        assert_eq!(
            jail::sent_here() - sent,
            2,
            "{case}: the sharp request decoded"
        );
    }
}

#[test]
fn the_window_binary_links_no_decoder_library() {
    let needed = elf::needed(Path::new(env!("CARGO_BIN_EXE_flea-gui")));
    assert!(
        !needed.is_empty(),
        "flea-gui names no libraries, so the reader is wrong"
    );
    let linked: Vec<&String> = needed.iter().filter(|name| is_decoder(name)).collect();
    assert!(linked.is_empty(), "flea-gui links {linked:?}");
}
