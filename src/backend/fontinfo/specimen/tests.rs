use super::*;
use crate::backend::testdir::TestDir;
use flea::bytename::ExactText;
use flea::ui_logic_doc_preview::font::CODE_LINES;
use std::collections::BTreeSet;
use std::fs;
use std::io::{BufReader, Cursor};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::Path;

pub(super) const FONT: &[u8] =
    include_bytes!("../../../../crates/flea-gui/tests/fonts/JetBrainsMono-Regular.ttf");
const TEXT: &str = "The quick brown fox jumps over the lazy dog";
const PALETTE: &str = "#ff1122,#33ff44,#ffff55,#5566ff,#ff66ff,#66ffff";
const FOREGROUND: Colour = [0xc1, 0xc2, 0xc3];

fn args(font: &Path, out: &Path, kind: &str, slot: &str) -> Vec<String> {
    [
        &*font.exact_text(),
        &*out.exact_text(),
        kind,
        slot,
        "#c1c2c3",
        "22,15,12",
        "",
        TEXT,
    ]
    .map(str::to_owned)
    .to_vec()
}

fn run(args: &[String]) -> i32 {
    let draw = || {
        let request = Request::parse(args)?;
        let files: Vec<_> = (0..request.count())
            .map(|index| File::create_new(request.output.join(format!("{index}.png"))))
            .collect::<Result<_, _>>()
            .ok()?;
        request.draw(files, false)
    };
    i32::from(draw().is_none())
}

fn decode(reader: impl std::io::BufRead + std::io::Seek) -> (u32, u32, Vec<u8>) {
    let mut png = png::Decoder::new(reader).read_info().unwrap();
    let mut pixels = vec![0; png.output_buffer_size().unwrap()];
    let info = png.next_frame(&mut pixels).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    assert_eq!(pixels.len(), info.width as usize * info.height as usize * 4);
    (info.width, info.height, pixels)
}

fn ink(pixels: &[u8]) -> BTreeSet<Colour> {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 0)
        .map(|pixel| pixel[..3].try_into().unwrap())
        .collect()
}

fn draw_rows(font: &Path, out: &Path, kind: &str, slot: &str) -> Vec<(u32, u32, Vec<u8>)> {
    assert_eq!(run(&args(font, out, kind, slot)), 0);
    read_rows(out, ROWS)
}

#[test]
fn font_r5_column_pangram_uses_two_rows_and_a_transparent_slot() {
    let sandbox = TestDir::new("font-specimen-two-lines");
    let font = sandbox.path().join("font.ttf");
    fs::write(&font, FONT).unwrap();
    let out = sandbox.dir("out");
    let arguments = args(&font, &out, "sheet", "column");
    let request = Request::parse(&arguments).unwrap();
    let lines = lines::specimens(&request);
    assert_eq!(lines[4].text, "The quick brown fox jumps");
    assert_eq!(lines[5].text, "over the lazy dog");
    assert_eq!(lines[6].text, "");
    assert_eq!(run(&arguments), 0);
    let skipped = decode(Cursor::new(fs::read(out.join("6.png")).unwrap()));
    assert_eq!(skipped, (1, 1, vec![0; 4]));
}

fn read_rows(out: &Path, count: usize) -> Vec<(u32, u32, Vec<u8>)> {
    assert_eq!(fs::read_dir(out).unwrap().count(), count);
    (0..count)
        .map(|index| {
            let path = out.join(format!("{index}.png"));
            let file = crate::backend::regfile::open_if_regular(&path, 0).unwrap();
            let (width, height, pixels) = decode(BufReader::new(file));
            let mask = pixels.as_chunks::<4>().0.iter().map(|pixel| pixel[3]);
            assert!(mask.clone().any(|alpha| alpha == 0));
            if (width, height) == (1, 1) {
                assert_eq!(pixels, [0; 4]);
            } else {
                assert!(mask.clone().any(|alpha| (1..255).contains(&alpha)));
            }
            (width, height, pixels)
        })
        .collect()
}

#[test]
fn sheet_writes_seven_transparent_rows_at_the_requested_sizes_and_exact_paths() {
    let sandbox = TestDir::new("font-specimen-sheet");
    let font = sandbox
        .path()
        .join(std::ffi::OsStr::from_bytes(b"font-\xff.ttf"));
    fs::write(&font, FONT).unwrap();
    let look = draw_rows(&font, &sandbox.dir("look"), "sheet", "look");
    let column_dir = sandbox
        .path()
        .join(std::ffi::OsStr::from_bytes(b"column-\xfe"));
    fs::create_dir(&column_dir).unwrap();
    let column = draw_rows(&font, &column_dir, "sheet", "column");
    assert!(look
        .iter()
        .chain(&column[..6])
        .all(|(_, _, rgba)| ink(rgba) == [FOREGROUND].into()));
    assert!(look[4..]
        .windows(2)
        .all(|pair| pair[0].0 > pair[1].0 && pair[0].1 > pair[1].1));
    assert_eq!(column[4].1, column[5].1);
    assert_eq!(column[6], (1, 1, vec![0; 4]));
    assert!(look[0].0 > column[0].0);
    let ink_height = |(width, _, rgba): &(u32, u32, Vec<u8>)| {
        rgba.chunks_exact(*width as usize * 4)
            .filter(|row| row.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0))
            .count()
    };
    let display_height = ink_height(&look[0]);
    assert!(
        display_height > 2 * ink_height(&look[4]),
        "a larger sample makes outlines clear"
    );
    assert!(
        look[0].1 as usize - display_height <= 4,
        "the display row does not reserve an empty descender band"
    );
    assert!(look[1].0 > column[1].0);
}

#[test]
fn inked_sheet_keeps_its_plain_rows_and_adds_one_code_sample() {
    let sandbox = TestDir::new("font-specimen-code");
    let font = sandbox.join("font.ttf");
    fs::write(&font, FONT).unwrap();
    let [_, green, _, blue, magenta, _]: [Colour; INKS] = csv(PALETTE, colour).unwrap();
    for slot in ["look", "column"] {
        let plain = draw_rows(&font, &sandbox.dir(&format!("{slot}-plain")), "sheet", slot);
        let rich_dir = sandbox.dir(&format!("{slot}-rich"));
        let mut rich_args = args(&font, &rich_dir, "sheet", slot);
        rich_args[6] = PALETTE.into();
        assert_eq!(run(&rich_args), 0);
        let rich = read_rows(&rich_dir, INKED_SHEET_FILES);
        assert_eq!(&rich[..ROWS], &plain);
        let (width, height, rgba) = &rich[ROWS];
        assert_eq!(*height as usize % CODE_LINES, 0);
        let cell = *width as usize * 4 * (*height as usize / CODE_LINES);
        let inks: Vec<_> = rgba.chunks_exact(cell).map(ink).collect();
        assert_eq!(inks[0], [blue, magenta, FOREGROUND].into());
        assert_eq!(inks[1], [green, blue, FOREGROUND].into());
        assert_eq!(inks[2], [FOREGROUND].into());
    }
}

#[test]
fn oversized_terminal_sizes_keep_the_inked_sheet() {
    let sandbox = TestDir::new("font-specimen-exact-size");
    let font = sandbox.join("font.ttf");
    fs::write(&font, FONT).unwrap();
    for slot in ["look", "column"] {
        for requested in [54, 400] {
            let out = sandbox.dir(&format!("{slot}-{requested}"));
            let mut arguments = args(&font, &out, "sheet", slot);
            arguments[5] = "66,45,36".into();
            arguments[6] = PALETTE.into();
            arguments.push(requested.to_string());
            assert_eq!(run(&arguments), 0, "{slot} with {requested}px code");
            let images = read_rows(&out, INKED_SHEET_FILES);
            let (width, height, rgba) = &images[ROWS];
            assert!(ink(rgba).len() > 1);
            assert!((*width as usize * *height as usize) <= 1024 * 1024);
            if requested == 54 {
                assert!(*height >= (requested + 2) * CODE_LINES as u32);
            }
        }
    }
}

#[test]
fn bad_arguments_files_and_existing_output_are_refused() {
    let sandbox = TestDir::new("font-specimen-guards");
    let font = sandbox.join("font.ttf");
    fs::write(&font, FONT).unwrap();
    let out = sandbox.dir("out");
    let valid = args(&font, &out, "sheet", "look");
    for (index, invalid) in [
        (0, "not-absolute"),
        (1, "not-absolute"),
        (2, "html"),
        (3, "grid"),
        (4, "#aabbc\u{1f98a}"),
        (5, "22,15,12,8"),
        (5, "22,15,0"),
        (5, "22,401,12"),
        (6, "#aabbcc"),
        (7, "x\nx"),
    ] {
        let mut args = valid.clone();
        args[index] = invalid.to_string();
        assert!(Request::parse(&args).is_none());
    }
    let mut long = valid.clone();
    long[7] = "x".repeat(TEXT_LIMIT + 1);
    assert_ne!(run(&long), 0);
    assert_ne!(run(&valid[..7]), 0);
    let oversized = sandbox.join("large.ttf");
    let large_output = sandbox.dir("large-out");
    File::create(&oversized)
        .unwrap()
        .set_len(FONT_LIMIT + 1)
        .unwrap();
    assert_ne!(run(&args(&oversized, &large_output, "sheet", "look")), 0);
    let broken = sandbox.file("invalid.ttf", "font-looking name, invalid bytes");
    assert_ne!(
        run(&args(&broken, &sandbox.dir("broken-out"), "sheet", "look")),
        0
    );
    assert_ne!(
        run(&args(&font, &sandbox.join("absent"), "sheet", "look")),
        0
    );
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
    let keep = sandbox.file("keep", "keep");
    symlink(&keep, out.join("0.png")).unwrap();
    assert_ne!(run(&valid), 0);
    assert_eq!(fs::read_to_string(keep).unwrap(), "keep");
}

#[test]
fn unsupported_glyphs_leave_space_without_painting_tofu() {
    let mut painter = raster::Painter::new(FONT).unwrap();
    let mut draw = |text| {
        let line = lines::Line::plain(text, 22, FOREGROUND);
        let mut bytes = Vec::new();
        painter
            .draw(&line, raster::ROW_PIXELS)
            .unwrap()
            .write(&mut bytes)
            .unwrap();
        decode(Cursor::new(bytes))
    };
    let (_, _, plain) = draw("A");
    let (_, _, with_missing) = draw("A\u{10FFFF}");
    let drawn = |rgba: &[u8]| {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] != 0)
            .count()
    };
    assert_eq!(drawn(&plain), drawn(&with_missing));
}

#[test]
fn unrenderable_sentence_rows_leave_the_rest_of_the_specimen_visible() {
    let sandbox = TestDir::new("font-specimen-blank-rows");
    let font = sandbox.join("font.ttf");
    fs::write(&font, FONT).unwrap();
    let out = sandbox.dir("out");
    let mut arguments = args(&font, &out, "sheet", "look");
    arguments[6] = PALETTE.into();
    arguments[7] = "\u{10ffff}".into();
    assert_eq!(run(&arguments), 0);
    let (w, h, pixels) = decode(Cursor::new(fs::read(out.join("4.png")).unwrap()));
    assert_eq!((w, h, pixels), (1, 1, vec![0; 4]));
    for row in [0, ROWS] {
        let (_, _, pixels) = decode(Cursor::new(
            fs::read(out.join(format!("{row}.png"))).unwrap(),
        ));
        assert!(!ink(&pixels).is_empty());
    }
}

#[test]
fn maximum_size_requests_fit_within_the_gui_budget() {
    let sandbox = TestDir::new("font-specimen-max-size");
    let font = sandbox.join("font.ttf");
    fs::write(&font, FONT).unwrap();
    for (kind, slot, inked) in [
        ("sheet", "look", false),
        ("sheet", "column", false),
        ("sheet", "look", true),
        ("sheet", "column", true),
    ] {
        let out = sandbox.dir(&format!("{kind}-{slot}-{inked}"));
        let mut args = args(&font, &out, kind, slot);
        args[5] = "400,400,400".into();
        if inked {
            args[6] = PALETTE.into();
        }
        assert_eq!(run(&args), 0, "{kind} {slot} {inked}");
        let mut area = 0;
        let count = if inked { INKED_SHEET_FILES } else { ROWS };
        for (index, (width, height, _)) in read_rows(&out, count).into_iter().enumerate() {
            let pixels = width as usize * height as usize;
            assert!(width <= 8192 && height <= 1400 && pixels <= 2 * 1024 * 1024);
            if index == ROWS {
                assert_eq!(height as usize % CODE_LINES, 0);
                assert!(pixels <= 1024 * 1024);
            }
            area += pixels;
        }
        assert!(area <= MAX_BATCH_PIXELS, "{kind} {slot}: {area} pixels");
    }
}

#[test]
fn short_custom_column_text_renders_the_intact_grapheme_on_each_line() {
    let sandbox = TestDir::new("font-specimen-graphemes");
    let font = sandbox.join("font.ttf");
    let out = sandbox.dir("out");
    fs::write(&font, FONT).unwrap();
    let mut args = args(&font, &out, "sheet", "column");
    args[7] = "e\u{301} \u{200d} \u{200b}".into();
    assert_eq!(run(&args), 0);
    let rows = read_rows(&out, ROWS);
    assert_eq!(rows[4], rows[5]);
    assert_eq!(rows[6], (1, 1, vec![0; 4]));
}

#[test]
fn sample_writes_three_intact_outline_rows_at_the_requested_sizes() {
    let sandbox = TestDir::new("font-sample-script");
    let font = sandbox.join("font.ttf");
    fs::write(&font, FONT).unwrap();
    let script = "\u{421}\u{44a}\u{435}\u{448}\u{44c} \u{436}\u{435} \u{435}\u{449}\u{451} \u{44d}\u{442}\u{438}\u{445} \u{43c}\u{44f}\u{433}\u{43a}\u{438}\u{445} \u{431}\u{443}\u{43b}\u{43e}\u{43a}";
    let mut painter = raster::Painter::new(FONT).unwrap();
    for slot in ["look", "column"] {
        let out = sandbox.dir(slot);
        let mut args = args(&font, &out, "sample", slot);
        args[7] = script.into();
        assert_eq!(run(&args), 0);
        let rows = read_rows(&out, 3);
        assert!(rows.windows(2).all(|pair| pair[0].0 > pair[1].0));
        for (index, px) in [22, 15, 12].into_iter().enumerate() {
            let expected = lines::Line::plain(script, px, FOREGROUND);
            let mut bytes = Vec::new();
            painter
                .draw(&expected, raster::ROW_PIXELS)
                .unwrap()
                .write(&mut bytes)
                .unwrap();
            assert_eq!(fs::read(out.join(format!("{index}.png"))).unwrap(), bytes);
        }
        args[6] = PALETTE.into();
        assert!(Request::parse(&args).is_none());
    }
}

#[test]
fn installed_noto_emoji_uses_its_own_colours_and_keeps_large_requests_bounded() {
    let font = Path::new("/usr/share/fonts/noto/NotoColorEmoji.ttf");
    if !font.is_file() {
        eprintln!(
            "skipped: Noto Color Emoji is not installed at {}",
            font.display()
        );
        return;
    }
    let sandbox = TestDir::new("font-sample-emoji");
    let [normal, large] =
        [("22,15,12", "#c1c2c3"), ("400,15,12", "#f0187b")].map(|(sizes, foreground)| {
            let out = sandbox.dir(sizes);
            let mut args = args(font, &out, "sample", "look");
            args[4] = foreground.into();
            args[5] = sizes.into();
            args[7] = "\u{1f600}\u{1f98b}\u{1f33f}\u{1f34b}\u{1f680}".into();
            assert_eq!(run(&args), 0);
            let rows = read_rows(&out, 3);
            assert!(rows.windows(2).all(|pair| pair[0].0 > pair[1].0));
            for (width, height, rgba) in &rows {
                assert!(*width <= 1024 && *height <= 256);
                assert!(ink(rgba).len() > 100);
            }
            rows
        });
    assert_eq!(normal[1..], large[1..], "emoji keep the font's own colors");
}

#[path = "density_tests.rs"]
mod density;
