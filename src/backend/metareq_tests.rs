use super::*;

#[test]
fn metadata_echoes_request_identity() {
    let line = meta_reply(4, &Meta::empty(), 27);
    assert!(line.ends_with(",\"token\":27}"));
    assert!(crate::jsondoc::parse(&line).is_ok());
}
#[test]
fn a_raw_copy_rides_the_meta_line_as_an_object_and_anything_else_as_null() {
    assert!(meta_line(3, &Meta::empty()).contains(r#""targetdir":false,"raw":null,"owner""#));
    let mut m = Meta::empty();
    m.raw = Some(Extracted {
        file: "/c/a \"b\".jpg".into(),
        width: 1620,
        height: 1080,
        orientation: 6,
    });
    let line = meta_line(3, &m);
    assert!(
        line.contains(r#""raw":{"file":"/c/a \"b\".jpg","w":1620,"h":1080,"orient":6},"owner""#),
        "{}",
        line
    );
    assert!(crate::jsondoc::parse(&line).is_ok());
}

use crate::backend::fifotest::{mkfifo, peek, FifoWriter, BOUND};
use crate::backend::linecount::LINE_BUDGET;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;

// Every test here reads a file, never media, so the probe subprocess is never spawned.
fn read2(path: &std::path::Path, text: bool) -> Meta {
    read(path, text, false, None)
}

#[test]
fn an_image_reports_its_pixels_and_asks_for_no_line_count() {
    let d = TestDir::new("metaimage");
    let p = d.join("shot.png");
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&2560u32.to_be_bytes());
    png.extend_from_slice(&1440u32.to_be_bytes());
    std::fs::write(&p, png).unwrap();
    let m = read(&p, false, false, None);
    assert_eq!((m.width, m.height), (2560, 1440));
    assert_eq!(m.lines, 0, "an image is never counted for lines");
}

#[test]
fn a_gif_reports_its_frames_beside_its_pixels_and_a_png_reports_none() {
    let d = TestDir::new("metagifframes");
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&[4, 0, 4, 0, 0, 0, 0]);
    for _ in 0..3 {
        gif.extend_from_slice(&[0x2C, 0, 0, 0, 0, 4, 0, 4, 0, 0, 2, 1, 7, 0]);
    }
    gif.push(0x3B);
    std::fs::write(d.join("clip.gif"), &gif).unwrap();
    let m = read(&d.join("clip.gif"), false, false, None);
    assert_eq!((m.width, m.height, m.frames), (4, 4, 3));
    assert!(meta_line(0, &m).contains(r#""lfailed":false,"frames":3,"photo":null,"target":"#));
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&8u32.to_be_bytes());
    png.extend_from_slice(&8u32.to_be_bytes());
    std::fs::write(d.join("shot.png"), png).unwrap();
    assert_eq!(read(&d.join("shot.png"), false, false, None).frames, 0);
}

#[test]
fn an_image_is_never_counted_for_lines_even_when_the_client_asks() {
    let d = TestDir::new("metaimagelines");
    let p = d.join("shot.png");
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&64u32.to_be_bytes());
    png.extend_from_slice(&64u32.to_be_bytes());
    // Bytes that happen to contain newlines, which is what every real bitmap contains.
    png.extend_from_slice(b"\n\n\n\n\n");
    std::fs::write(&p, png).unwrap();
    let m = read(&p, true, false, None);
    assert_eq!((m.width, m.height), (64, 64));
    assert_eq!(
        m.lines, 0,
        "the newlines in a bitmap are a number nothing should be shown"
    );
}

#[test]
fn a_text_file_counts_its_lines_including_one_with_no_trailing_newline() {
    let d = TestDir::new("metalines");
    assert_eq!(read2(&d.file("three.txt", "a\nb\nc\n"), true).lines, 3);
    assert_eq!(
        read2(&d.file("noeol.txt", "a\nb\nc"), true).lines,
        3,
        "the last line still counts"
    );
    assert_eq!(read2(&d.file("one.txt", "single"), true).lines, 1);
    assert_eq!(
        read2(&d.file("empty.txt", ""), true).lines,
        0,
        "an empty file has no lines"
    );
    assert_eq!(read2(&d.file("blank.txt", "\n"), true).lines, 1);
}

#[test]
fn a_line_count_that_never_happened_says_so_on_the_wire() {
    let d = TestDir::new("metalinesdenied");
    let path = d.file("denied.txt", "a\nb\nc\n");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let denied = read2(&path, true);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let empty = read2(&d.file("empty.txt", ""), true);
    // These two carried the same three values until lfailed, which read as "this file is empty".
    assert!(
        meta_line(1, &empty).contains(r#""lines":0,"partial":false,"lfailed":false"#),
        "{}",
        meta_line(1, &empty)
    );
    assert!(
        meta_line(2, &denied).contains(r#""lines":0,"partial":false,"lfailed":true"#),
        "{}",
        meta_line(2, &denied)
    );
    // A row nobody asked for a count of never claims a failure either.
    assert!(!read2(&d.file("unasked.txt", "a\n"), false).lines_failed);
}

#[test]
fn a_huge_file_stops_at_the_budget_and_says_the_count_is_partial() {
    let d = TestDir::new("metabudget");
    let body = "x\n".repeat((LINE_BUDGET as usize) / 2 + 1000);
    let p = d.file("huge.log", &body);
    let m = read(&p, true, false, None);
    assert!(
        m.lines_partial,
        "a count that stopped at the budget must say so"
    );
    assert!(m.lines > 0);
}

#[test]
fn a_symlink_reports_its_target_and_whether_that_target_is_a_directory() {
    let d = TestDir::new("metalink");
    d.dir("realdir");
    d.file("real.txt", "body");
    std::os::unix::fs::symlink("realdir", d.join("linkdir")).unwrap();
    std::os::unix::fs::symlink("real.txt", d.join("linkfile")).unwrap();
    std::os::unix::fs::symlink("nowhere", d.join("broken")).unwrap();

    let m = read2(&d.join("linkdir"), false);
    assert_eq!(m.target, "realdir");
    assert!(
        m.target_is_dir,
        "the mark follows the target, so the column has to know"
    );

    let m = read2(&d.join("linkfile"), false);
    assert_eq!(m.target, "real.txt");
    assert!(!m.target_is_dir);

    let m = read2(&d.join("broken"), false);
    assert_eq!(
        m.target, "nowhere",
        "a broken link still tells the truth about where it points"
    );
    assert!(!m.target_is_dir);
}

#[test]
fn a_row_that_is_none_of_those_answers_zeroes_rather_than_failing() {
    let d = TestDir::new("metanothing");
    let m = read2(&d.join("never-existed"), true);
    assert_eq!((m.width, m.height, m.lines), (0, 0, 0));
    assert!(m.target.is_empty());
    assert!(
        m.owner.is_empty(),
        "a path that is not there has no owner to name"
    );
}

#[test]
fn a_file_carries_its_owner_and_the_line_puts_it_on_the_wire_escaped() {
    let d = TestDir::new("metaowner");
    let m = read2(&d.file("mine.txt", "body"), false);
    assert!(
        !m.owner.is_empty(),
        "the test runner's uid is a local account on this box"
    );
    assert!(meta_line(1, &m).ends_with(&format!(r#""owner":"{}"}}"#, m.owner)));
    let mut odd = Meta::empty();
    odd.owner = "say \"hi\"".to_string();
    assert!(meta_line(1, &odd).ends_with(r#""owner":"say \"hi\""}"#));
}

#[test]
fn an_archive_puts_its_exact_count_and_its_first_names_on_the_wire() {
    let mut m = Meta::empty();
    m.entries = 214;
    m.unpacked = 3400;
    m.names = vec![
        Entry {
            name: "ui".to_string(),
            is_dir: true,
        },
        Entry {
            name: "say \"hi\".txt".to_string(),
            is_dir: false,
        },
    ];
    let line = meta_line(2, &m);
    assert!(
        line.contains(r#""entries":214"#),
        "the count is exact, never a cap: {}",
        line
    );
    assert!(
        line.contains(r#""names":[{"n":"ui","d":true},{"n":"say \"hi\".txt","d":false}]"#),
        "a name is escaped like every other string on this wire: {}",
        line
    );
    assert!(line.contains(r#""afailed":false"#));
}

#[test]
fn a_listing_that_failed_says_so_rather_than_answering_zero_entries() {
    let mut m = Meta::empty();
    m.archive_failed = true;
    assert!(meta_line(2, &m).contains(r#""afailed":true"#));
    assert!(meta_line(2, &Meta::empty()).contains(r#""names":[]"#));
}

#[test]
fn the_line_escapes_a_target_like_every_other_string_on_this_wire() {
    let mut m = Meta::empty();
    m.target = "/tmp/say \"hi\"".to_string();
    assert!(meta_line(4, &m).contains(r#""target":"/tmp/say \"hi\"""#));
    assert!(meta_line(4, &m).starts_with(r#"{"t":"meta","row":4,"w":0,"h":0"#));
}

#[test]
fn a_turned_photo_s_orientation_rides_on_the_same_line_and_as_stored_reads_one() {
    assert!(meta_line(4, &Meta::empty()).contains(r#""h":0,"orient":1,"ms""#));
    let d = crate::backend::testdir::TestDir::new("metaorient");
    // FFD8, APP1 "Exif\0\0" with IFD0's one entry naming orientation 6, then SOF0 carrying 4000 x 3000.
    let mut v = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x22];
    v.extend_from_slice(b"Exif\0\0II\x2A\x00\x08\x00\x00\x00\x01\x00\x12\x01\x03\x00\x01\x00\x00\x00\x06\x00\x00\x00\x00\x00\x00\x00");
    v.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08, 0x0B, 0xB8, 0x0F, 0xA0]);
    v.extend_from_slice(&[0u8; 8]);
    let path = d.join("phone.jpg");
    std::fs::write(&path, &v).unwrap();
    let m = read(&path, false, false, None);
    assert_eq!((m.width, m.height, m.orientation), (4000, 3000, 6));
    assert!(meta_line(1, &m).contains(r#""w":4000,"h":3000,"orient":6,"#));
}

// Submit the same metadata job as the request router and read its OpMsg.
fn answered(path: &std::path::Path) -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut workers = Workers::default();
    workers.submit(
        None,
        Job {
            row: 7,
            path: path.to_path_buf(),
            text: true,
            media: false,
            archive: None,
            token: 0,
            tx,
        },
    );
    match rx.recv_timeout(BOUND) {
        Ok(OpMsg::Meta { line }) => Some(line),
        _ => None,
    }
}

#[test]
fn a_meta_request_on_a_fifo_answers_rather_than_leaving_the_row_waiting_forever() {
    let d = TestDir::new("metafifo");
    let lonely = d.join("lonely");
    mkfifo(&lonely);
    let line = answered(&lonely).expect("a fifo with no writer must still answer");
    assert!(line.contains(r#""w":0,"h":0"#), "{}", line);
    assert!(
        line.contains(r#""lines":0,"partial":false,"lfailed":true"#),
        "{}",
        line
    );
    let fed = d.join("fed");
    mkfifo(&fed);
    // feeding returns only once the bytes are in the pipe, or this case degenerates into the writerless one.
    let mut writer = FifoWriter::feeding(&fed, "a\nb\nc\n", &d.join("wrote"));
    let answer = answered(&fed);
    let left = peek(fed);
    let stopped = writer.stop();
    let line = answer.expect("a fifo with a writer must answer without reading it");
    assert!(
        line.contains(r#""lines":0,"partial":false,"lfailed":true"#),
        "{}",
        line
    );
    assert_eq!(
        left,
        b"a\nb\nc\n".to_vec(),
        "a meta request must never eat a pipe someone else is reading"
    );
    assert!(
        stopped,
        "the writer this test started is killed by its own pid"
    );
}

#[test]
fn meta_read_opens_text_png_and_gif_only_once() {
    let d = TestDir::new("meta-single-open");
    let txt = d.file("notes.txt", "one\ntwo\nthree\n");
    let (m_txt, opens_txt) = crate::backend::regfile::count_opens(|| read(&txt, true, false, None));
    assert_eq!(m_txt.lines, 3);
    assert_eq!(opens_txt, 1, "text file must be opened once for header + line count");

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&64u32.to_be_bytes());
    png.extend_from_slice(&32u32.to_be_bytes());
    let png_path = d.join("pic.png");
    std::fs::write(&png_path, png).unwrap();
    let (m_png, opens_png) =
        crate::backend::regfile::count_opens(|| read(&png_path, false, false, None));
    assert_eq!((m_png.width, m_png.height, m_png.frames), (64, 32, 0));
    assert_eq!(opens_png, 1, "PNG must not be reopened for gif_frames");

    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&[4, 0, 4, 0, 0, 0, 0]);
    for _ in 0..2 {
        gif.extend_from_slice(&[0x2C, 0, 0, 0, 0, 4, 0, 4, 0, 0, 2, 1, 7, 0]);
    }
    gif.push(0x3B);
    let gif_path = d.join("anim.gif");
    std::fs::write(&gif_path, gif).unwrap();
    let (m_gif, opens_gif) =
        crate::backend::regfile::count_opens(|| read(&gif_path, false, false, None));
    assert_eq!((m_gif.width, m_gif.height, m_gif.frames), (4, 4, 2));
    assert_eq!(opens_gif, 1, "GIF must be opened once for header + frames");
}

#[test]
fn cursor_desync_cases_rewind_for_line_counts_and_host_probes() {
    use std::io::{Read, Seek};
    let d = TestDir::new("meta-cursor-rewind");
    let small = d.join("small.csv");
    std::fs::write(&small, b"\xFF\xD8\nline2\nline3\n").unwrap();
    let m = read(&small, true, false, None);
    assert_eq!((m.width, m.lines, m.lines_failed), (0, 3, false));

    let pad = |prefix: &[u8], rows: usize| {
        let mut out = prefix.to_vec();
        for _ in 0..rows { out.extend_from_slice(b"row,val\n"); }
        out
    };
    let cases: [(&str, Vec<u8>, u64); 4] = [
        ("report.csv", pad(b"\xFF\xD8\nline2\nline3\n", 2000), 2003),
        ("early_eoi.csv", pad(b"\xFF\xD8\xFF\xD9\nline2\nline3\n", 2000), 2003),
        ("zero.gif", { let mut g = b"GIF89a\x00\x00\x04\x00\x00\x00\x00\x21\xfe".to_vec(); for _ in 0..40 { g.push(250); g.extend_from_slice(&[b'a'; 250]); } g.extend_from_slice(b"\x00\x3b\n"); pad(&g, 2000) }, 2001),
        ("zero.png", pad(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x00\x00\x00\x00\x04\n", 2000), 2003),
    ];
    for (name, bytes, want) in cases {
        let path = d.join(name);
        std::fs::write(&path, bytes).unwrap();
        let m = read(&path, true, false, None);
        assert_eq!((m.width, m.lines, m.lines_partial, m.lines_failed), (0, want, false, false), "{name}");
    }

    // Host-decoded > 64 KiB file starting with FF D8: imageformats must seek back to initial.len() before reading rest.
    let svg = d.join("corrupt.svg");
    std::fs::write(&svg, pad(b"\xFF\xD8\n", 9000)).unwrap();
    let mut reg = crate::backend::regfile::open_regular(&svg).unwrap();
    let mut head = Vec::new();
    (&mut reg).take(imagesize::PROBE as u64).read_to_end(&mut head).unwrap();
    let mut moved = false;
    assert!(crate::backend::imageformats::header_from(&svg, &mut reg, &head, &mut moved).is_none());
    assert!(moved);
    assert_eq!(reg.stream_position().unwrap(), 65_536, "imageformats must seek back to initial.len() before reading rest");
    let m_svg = read(&svg, true, false, None);
    assert_eq!((m_svg.width, m_svg.lines, m_svg.lines_failed), (0, 9001, false));
}
