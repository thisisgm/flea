// Strip metadata with real ImageMagick: batch and legacy outputs bake every EXIF orientation into the pixels.
use super::codecs::has_encoder;
use super::*;
use crate::backend::{convert, model3d::codecs::crc32};
use std::path::Path;

const NAMES: [&str; 8] = [
    "TopLeft",
    "TopRight",
    "BottomRight",
    "BottomLeft",
    "LeftTop",
    "RightTop",
    "RightBottom",
    "LeftBottom",
];
// The stored picture is red, blue over lime, white; each orientation displays its quadrants so.
const UPRIGHT: [&str; 8] = [
    "RBGW", "BRWG", "WGBR", "GWRB", "RGBW", "GRWB", "WBGR", "BWRG",
];
const FORMATS: [(&str, &str); 7] = [
    ("jpg", "JPEG"),
    ("png", "PNG"),
    ("webp", "WEBP"),
    ("avif", "AVIF"),
    ("heic", "HEIC"),
    ("tiff", "TIFF"),
    ("bmp", "BMP"),
];

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut typed = kind.to_vec();
    typed.extend_from_slice(data);
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&typed);
    out.extend_from_slice(&crc32(&typed).to_be_bytes());
    out
}

// A PNG eXIf chunk before the first IDAT: a little-endian TIFF block with one Orientation entry.
fn with_exif(png: &[u8], orientation: u16) -> Vec<u8> {
    let mut exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    exif.extend_from_slice(&orientation.to_le_bytes());
    exif.extend_from_slice(&[0; 6]);
    let idat = png.windows(4).position(|w| w == b"IDAT").unwrap() - 4;
    let mut out = png[..idat].to_vec();
    out.extend(chunk(b"eXIf", &exif));
    out.extend_from_slice(&png[idat..]);
    out
}

// The four stored quadrants, each read as its nearest fixture colour, so lossy codecs still answer.
fn quadrants(dir: &TestDir, path: &Path) -> String {
    let mut first = path.as_os_str().to_owned();
    first.push("[0]");
    let argv = ["magick", "-define", "filename:literal=true", "-read"];
    let mut argv: Vec<String> = argv.map(String::from).to_vec();
    argv.push(Path::new(&first).display().to_string());
    argv.extend(
        [
            "-scale",
            "2x2!",
            "-depth",
            "8",
            "-compress",
            "none",
            "ppm:-",
        ]
        .map(String::from),
    );
    let ppm = tool(dir, argv);
    const PPM_HEADER_TOKENS: usize = 4;
    // P3 2 2 255 255 0 0 0 0 255 0 255 0 255 255 255
    let values: Vec<i32> = ppm
        .split_whitespace()
        .skip(PPM_HEADER_TOKENS)
        .map(|v| v.parse().unwrap())
        .collect();
    let colours = [
        ('R', [255, 0, 0]),
        ('B', [0, 0, 255]),
        ('G', [0, 255, 0]),
        ('W', [255, 255, 255]),
    ];
    values
        .chunks(3)
        .map(|px| {
            let distance = |c: &[i32; 3]| (0..3).map(|i| (px[i] - c[i]).pow(2)).sum::<i32>();
            colours.iter().min_by_key(|(_, c)| distance(c)).unwrap().0
        })
        .collect()
}

// Every orientation carrier each written format has: none may survive a strip.
fn carriers(format: &str, bytes: &[u8]) -> Vec<&'static str> {
    let marks: &[&'static str] = match format {
        "png" => &["orNT", "eXIf", "zTXt", "tEXt", "iTXt"],
        "jpg" => &["Exif\0\0"],
        "webp" => &["EXIF"],
        "avif" | "heic" => &["irot", "imir", "Exif"],
        _ => &[],
    };
    let found = |mark: &str| bytes.windows(mark.len()).any(|w| w == mark.as_bytes());
    marks.iter().copied().filter(|mark| found(mark)).collect()
}

fn check(dir: &TestDir, output: &Path, format: &str, codec: &str, orientation: usize) {
    let facts = tool(
        dir,
        vec![
            "magick".into(),
            "identify".into(),
            "-format".into(),
            "%m %w %h %[orientation] [%[EXIF:*]]".into(),
            output.display().to_string(),
        ],
    );
    let size = if orientation <= 4 { "24 16" } else { "16 24" };
    let what = format!(
        "{format} from orientation {orientation} ({})",
        output.display()
    );
    assert!(
        facts.starts_with(&format!("{codec} {size} ")),
        "{what}: {facts}"
    );
    // TIFF writes its baseline TopLeft tag, and HEIF reports TopLeft after applying any stored transform.
    assert!(
        facts.ends_with(" Undefined []") || facts.ends_with(" TopLeft []"),
        "{what}: {facts}"
    );
    let bytes = std::fs::read(output).unwrap();
    assert_eq!(carriers(format, &bytes), Vec::<&str>::new(), "{what}");
    assert_eq!(quadrants(dir, output), UPRIGHT[orientation - 1], "{what}");
}

#[test]
fn convert_orient_real_strip_bakes_every_orientation_upright_and_leaves_no_tag() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    assert!(
        ready(&["magick", "bwrap", "prlimit"]),
        "orientation proof needs real tools"
    );
    let mut rig = Rig::new(false);
    let plain = rig.dir.join("plain.png");
    let quadrant = |colour: &str| ["-size", "12x8", colour].map(String::from);
    let mut argv = vec!["magick".to_string()];
    argv.extend(quadrant("xc:red"));
    argv.extend(quadrant("xc:blue"));
    argv.extend(["+append", "("].map(String::from));
    argv.extend(quadrant("xc:lime"));
    argv.extend(quadrant("xc:white"));
    argv.extend(["+append", ")", "-append"].map(String::from));
    argv.push(plain.display().to_string());
    tool(&rig.dir, argv);
    let plain = std::fs::read(&plain).unwrap();
    let formats = tool(
        &rig.dir,
        vec!["magick".into(), "-list".into(), "format".into()],
    );
    println!(
        "{}",
        tool(&rig.dir, vec!["magick".into(), "-version".into()])
    );
    let mut checked = 0;
    for orientation in 1..=8 {
        let png = rig.dir.join(&format!("photo-{orientation}.png"));
        std::fs::write(&png, with_exif(&plain, orientation as u16)).unwrap();
        let jpg = rig.dir.join(&format!("photo-{orientation}.jpg"));
        tool(
            &rig.dir,
            vec![
                "magick".into(),
                png.display().to_string(),
                jpg.display().to_string(),
            ],
        );
        for source in [&png, &jpg] {
            let read = tool(
                &rig.dir,
                vec![
                    "magick".into(),
                    "identify".into(),
                    "-format".into(),
                    "%[orientation]".into(),
                    source.display().to_string(),
                ],
            );
            assert_eq!(read, NAMES[orientation - 1], "fixture {}", source.display());
            let original = std::fs::read(source).unwrap();
            for (format, codec) in FORMATS {
                if !has_encoder(&formats, codec) {
                    println!("{format}: no {codec} encoder here, not checked");
                    continue;
                }
                let command = format!(
                    r#"{{"c":"convertbatch","requestId":83,"path":"{}","format":"{format}","strip":true}}"#,
                    source.display()
                );
                let replies = rig.ask(&command, "convertdone");
                assert!(field_bool(replies.last().unwrap(), "ok"), "{replies:?}");
                let batch = rig.dir.join(&printconvert::converted_name(source, format));
                check(&rig.dir, &batch, format, codec, orientation);
                let stem = source.file_name().unwrap().to_string_lossy();
                let legacy = rig.dir.join(&format!("legacy {stem}.{format}"));
                tool(&rig.dir, convert::argv(source, &legacy, true));
                check(&rig.dir, &legacy, format, codec, orientation);
                std::fs::remove_file(&batch).unwrap();
                std::fs::remove_file(&legacy).unwrap();
                checked += 2;
            }
            assert_eq!(std::fs::read(source).unwrap(), original);
        }
    }
    println!("orientation strip: {checked} outputs upright with no orientation left");
}
