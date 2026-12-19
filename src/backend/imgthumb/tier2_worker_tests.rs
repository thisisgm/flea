use super::worker_tests::{finish_test_worker, send_job, spawn_test_worker};
use super::*;
use crate::backend::testdir::TestDir;
use crate::backend::workerlink::Heard;
use flea::forkjail::{BAD_IMAGE, NO_CODEC, SUCCEEDED};
use std::fs::File;
use std::io::{Seek, SeekFrom};

fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [&((data.len() + 8) as u32).to_be_bytes()[..], kind, data].concat()
}

#[test]
fn seekable_worker_reads_cover_after_large_audio_stream_and_packs_bgra() {
    let Some(abi) = landlock_abi() else {
        return;
    };
    let codecs = Codecs::load().expect("image codecs");
    let dir = TestDir::new("tier2-seekable-worker");
    let input = dir.join("large.m4a");
    let mut file = File::create(&input).unwrap();
    let cover = codecs.png.encode(&[12, 34, 56, 255], 1, 1, 4).unwrap();
    let data = atom(b"data", &[&[0; 8][..], &cover].concat());
    let items = atom(b"ilst", &atom(b"covr", &data));
    let meta = atom(b"meta", &[&[0; 4][..], &items].concat());
    let moov = atom(b"moov", &atom(b"udta", &meta));
    let stream_end = MAX_INPUT_BYTES as u32 + 4096;
    file.write_all(&stream_end.to_be_bytes()).unwrap();
    file.write_all(b"mdat").unwrap();
    file.seek(SeekFrom::Start(u64::from(stream_end))).unwrap();
    file.write_all(&moov).unwrap();
    drop(file);

    let output = dir.file("thumb.pack", "");
    let (pid, socket) = spawn_test_worker(codecs, abi, Duration::from_secs(5));
    let reply = send_job(
        &socket,
        &input,
        &output,
        256,
        ImageFormat::AudioArt.as_byte() | RAW_PACK_FLAG,
    );
    finish_test_worker(socket, pid);
    assert!(matches!(reply, Heard::Byte(SUCCEEDED)));
    let pack = std::fs::read(&output).unwrap();
    let (width, height, bgra, png) = flea::rawthumb::unpack_pak(&pack).unwrap();
    assert_eq!((width, height, bgra), (1, 1, &[56, 34, 12, 255][..]));
    assert_eq!(codecs.png.decode(png).unwrap().pixels, [12, 34, 56, 255]);
}

#[test]
fn tier2_worker_reports_bad_containers_and_optional_font_codec() {
    let Some(abi) = landlock_abi() else {
        return;
    };
    let codecs = Codecs::load().expect("image codecs");
    let dir = TestDir::new("tier2-worker-replies");
    let bad = dir.file("empty", "");
    let font = dir.join("font.ttf");
    std::fs::write(
        &font,
        include_bytes!("../../../crates/flea-gui/tests/fonts/JetBrainsMono-Regular.ttf"),
    ).unwrap();
    let out = dir.file("thumb.png", "");
    let (pid, socket) = spawn_test_worker(codecs, abi, Duration::from_secs(5));
    for id in 6..=11 {
        let expected = if id == 8 && codecs.freetype.is_none() { NO_CODEC } else { BAD_IMAGE };
        let reply = send_job(&socket, &bad, &out, 256, id);
        assert!(matches!(reply, Heard::Byte(byte) if byte == expected), "wire ID {id}");
    }
    let reply = send_job(&socket, &font, &out, 256, ImageFormat::Font.as_byte());
    finish_test_worker(socket, pid);
    if codecs.freetype.is_some() {
        assert!(matches!(reply, Heard::Byte(SUCCEEDED)));
        let specimen = codecs.png.decode(&std::fs::read(out).unwrap()).unwrap();
        assert_eq!((specimen.width, specimen.height), (256, 256));
    } else {
        assert!(matches!(reply, Heard::Byte(NO_CODEC)));
    }
}
