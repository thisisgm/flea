use super::*;
use std::io::Cursor;

const FRONT: &[u8] = b"\xff\xd8\xff\xe0front";
const BACK: &[u8] = b"\x89PNGback";

fn cover(bytes: &[u8]) -> Option<Vec<u8>> {
    extract(&mut Input::new(Cursor::new(bytes)).unwrap())
}

fn synchsafe(size: usize) -> [u8; 4] {
    [21, 14, 7, 0].map(|shift| ((size >> shift) & 127) as u8)
}

fn apic(jpeg: &[u8], kind: u8, version: u8, flags: u8) -> Vec<u8> {
    let format: &[u8] = if version == 2 { b"PIC" } else { b"APIC" };
    let mut frame = format.to_vec();
    let mime: &[u8] = if version == 2 { b"JPG" } else { b"image/jpeg\0" };
    let data = [&[0], mime, &[kind, 0], jpeg].concat();
    if version == 2 {
        frame.extend_from_slice(&(data.len() as u32).to_be_bytes()[1..]);
    } else {
        let size = if version == 4 { synchsafe(data.len()) } else { (data.len() as u32).to_be_bytes() };
        frame.extend_from_slice(&size);
        frame.extend_from_slice(&[0, flags]);
    }
    frame.extend_from_slice(&data);
    frame
}

fn id3(version: u8, flags: u8, frames: &[u8]) -> Vec<u8> {
    [b"ID3".as_slice(), &[version, 0, flags], &synchsafe(frames.len()), frames].concat()
}

#[test]
fn id3_v22_pic_v23_apic_and_v24_unsync_choose_front_cover() {
    for version in 2..=3 {
        let back = apic(BACK, 4, version, 0);
        let front = apic(FRONT, 3, version, 0);
        assert_eq!(cover(&id3(version, 0, &back)).as_deref(), Some(BACK));
        assert_eq!(cover(&id3(version, 0, &[back, front].concat())).as_deref(), Some(FRONT));
    }
    let frame = apic(b"\xff\xd8\xff\0\xe0front", 3, 4, 2);
    assert_eq!(cover(&id3(4, 0, &frame)).as_deref(), Some(FRONT));

    let mut global = apic(FRONT, 3, 3, 0);
    let marker = global.windows(2).position(|w| w == [0xff, 0xe0]).unwrap();
    global.insert(marker + 1, 0);
    assert_eq!(cover(&id3(3, 0x80, &global)).as_deref(), Some(FRONT));
}

fn flac_picture(art: &[u8]) -> Vec<u8> {
    let mime = b"image/jpeg";
    [
        &3u32.to_be_bytes()[..], &(mime.len() as u32).to_be_bytes(), mime,
        &[0; 20], &(art.len() as u32).to_be_bytes(), art,
    ].concat()
}

#[test]
fn flac_skips_other_blocks_and_reads_picture() {
    let picture = flac_picture(FRONT);
    let size = picture.len() as u8;
    let bytes = [b"fLaC".as_slice(), &[0, 0, 0, 1, 0, 0x86, 0, 0, size], &picture].concat();
    assert_eq!(cover(&bytes).as_deref(), Some(FRONT));
    assert!(cover(&bytes[..bytes.len() - 1]).is_none());
}

fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [&((data.len() + 8) as u32).to_be_bytes()[..], kind, data].concat()
}

#[test]
fn m4a_skips_mdat_and_follows_the_cover_atom_path() {
    let data = atom(b"data", &[&[0; 8][..], FRONT].concat());
    let ilst = atom(b"ilst", &atom(b"covr", &data));
    let meta = atom(b"meta", &[&[0; 4][..], &ilst].concat());
    let moov = atom(b"moov", &atom(b"udta", &meta));
    let mdat = atom(b"mdat", &atom(b"covr", &atom(b"data", BACK)));
    assert_eq!(cover(&[mdat, moov].concat()).as_deref(), Some(FRONT));
}

fn page(packet: &[u8], flags: u8, lacing: &[u8]) -> Vec<u8> {
    let mut head = [0; 27];
    head[..4].copy_from_slice(b"OggS");
    head[5] = flags;
    head[26] = lacing.len() as u8;
    [&head[..], lacing, packet].concat()
}

#[test]
fn ogg_and_opus_comments_can_span_header_pages() {
    let encoded = b"AAAAAwAAAAppbWFnZS9qcGVnAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAJ/9j/4GZyb250";
    assert_eq!(base64_fixture(encoded), flac_picture(FRONT));
    let field = [b"METADATA_BLOCK_PICTURE=".as_slice(), encoded].concat();
    for (id, tag) in [(b"OpusHead".as_slice(), b"OpusTags".as_slice()), (b"\x01vorbis", b"\x03vorbis")] {
        let vendor = [b'X'; 260];
        let packet = [tag, &260u32.to_le_bytes(), &vendor, &1u32.to_le_bytes(), &(field.len() as u32).to_le_bytes(), &field].concat();
        let bytes = [
            page(id, 2, &[id.len() as u8]),
            page(&packet[..255], 0, &[255]),
            page(&packet[255..], 1, &[(packet.len() - 255) as u8]),
        ].concat();
        assert_eq!(cover(&bytes).as_deref(), Some(FRONT));
    }
}

fn base64_fixture(encoded: &[u8]) -> Vec<u8> {
    crate::backend::model3d::codecs::base64_bounded(std::str::from_utf8(encoded).unwrap(), 1024).unwrap()
}
