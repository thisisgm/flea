use super::container::{Input, MAX_ART};
use std::io::{Read, Seek};

const JPEG_HEADER: u64 = 28;
const MAX_RESOURCES: usize = 16_384;

pub(super) struct ExtractedArt {
    pub(super) bytes: Vec<u8>,
    pub(super) swap_rb: bool,
}

pub(super) fn extract<R: Read + Seek>(input: &mut Input<R>) -> Option<ExtractedArt> {
    let header = input.array::<26>(0)?;
    if &header[..4] != b"8BPS" || !matches!(header[4..6], [0, 1 | 2])
        || header[6..12] != [0; 6]
    {
        return None;
    }
    let colors = u64::from(u32::from_be_bytes(input.array(26)?));
    let resources = 30 + colors;
    let len = u64::from(u32::from_be_bytes(input.array(resources)?));
    let mut at = resources + 4;
    let end = at + len;
    if end > input.len {
        return None;
    }
    let mut legacy = None;
    for _ in 0..MAX_RESOURCES {
        if end.saturating_sub(at) < 12 {
            break;
        }
        let [a, b, c, d, hi, lo, name] = input.array(at)?;
        if [a, b, c, d] != *b"8BIM" {
            return None;
        }
        let id = u16::from_be_bytes([hi, lo]);
        let size_at = at + 6 + (u64::from(name) + 1).next_multiple_of(2);
        if size_at + 4 > end {
            return None;
        }
        let len = u64::from(u32::from_be_bytes(input.array(size_at)?));
        let data = size_at + 4;
        at = data + len.next_multiple_of(2);
        if at > end {
            return None;
        }
        if !matches!(id, 1033 | 1036) || len < JPEG_HEADER
            || input.array::<4>(data)? != 1u32.to_be_bytes()
        {
            continue;
        }
        let size = u32::from_be_bytes(input.array(data + 20)?) as usize;
        let jpeg = data + JPEG_HEADER;
        if size > MAX_ART || size as u64 > len - JPEG_HEADER || size < 2
            || input.array::<2>(jpeg)? != [0xff, 0xd8]
        {
            continue;
        }
        if id == 1036 {
            return Some(ExtractedArt { bytes: input.bytes(jpeg, size, MAX_ART)?, swap_rb: false });
        }
        legacy.get_or_insert((jpeg, size));
    }
    let (jpeg, size) = legacy?;
    // Photoshop 4 resource 1033 stores the JPEG in BGR order.
    Some(ExtractedArt { bytes: input.bytes(jpeg, size, MAX_ART)?, swap_rb: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::imgthumb::worker_tests::{finish_test_worker, send_job, spawn_test_worker};
    use crate::backend::imgthumb::{landlock_abi, Codecs, ImageFormat, RAW_PACK_FLAG};
    use crate::backend::testdir::TestDir;
    use crate::backend::workerlink::Heard;
    use flea::forkjail::SUCCEEDED;
    use std::io::Cursor;
    use std::process::Command;
    use std::time::Duration;

    const JPEG: &[u8] = b"\xff\xd8rgb\xff\xd9";

    fn resource(id: u16, data: &[u8]) -> Vec<u8> {
        let mut out = b"8BIM".to_vec();
        out.extend_from_slice(&id.to_be_bytes());
        out.extend_from_slice(&[0; 2]);
        out.extend_from_slice(&((JPEG_HEADER as usize + data.len()) as u32).to_be_bytes());
        let mut header = [0; JPEG_HEADER as usize];
        header[..4].copy_from_slice(&1u32.to_be_bytes());
        header[20..24].copy_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(data);
        if !data.len().is_multiple_of(2) {
            out.push(0);
        }
        out
    }

    fn document(version: u8, resources: &[u8]) -> Vec<u8> {
        let mut bytes = b"8BPS".to_vec();
        bytes.extend_from_slice(&[0, version]);
        bytes.extend_from_slice(&[0; 20]);
        bytes.extend_from_slice(&2u32.to_be_bytes());
        bytes.extend_from_slice(&[0; 2]);
        bytes.extend_from_slice(&(resources.len() as u32).to_be_bytes());
        bytes.extend_from_slice(resources);
        bytes
    }

    #[test]
    fn psd_and_psb_prefer_rgb_jpeg_resources() {
        let resources = [resource(1033, b"\xff\xd8bgr"), resource(1036, JPEG)].concat();
        for version in [1, 2] {
            let mut bytes = document(version, &resources);
            let mut input = Input::new(Cursor::new(&bytes)).unwrap();
            let art = extract(&mut input).unwrap();
            assert_eq!(art.bytes.as_slice(), JPEG);
            assert!(!art.swap_rb);
            bytes.pop();
            let mut input = Input::new(Cursor::new(&bytes)).unwrap();
            assert!(extract(&mut input).is_none());
        }
    }

    #[test]
    fn psd_worker_packs_true_colors_for_both_thumbnail_resource_orders() {
        let Some(abi) = landlock_abi() else {
            return;
        };
        let codecs = Codecs::load().expect("image codecs");
        if codecs.jpeg.is_none() || Command::new("magick").arg("--version").output().is_err() {
            return;
        }
        let dir = TestDir::new("tier2-psd-colors");
        let (pid, socket) = spawn_test_worker(codecs, abi, Duration::from_secs(15));
        for (id, color) in [(1033, "xc:blue"), (1036, "xc:red")] {
            let patch = Command::new("magick")
                .args(["-size", "8x8", color, "-strip", "-quality", "98", "jpeg:-"])
                .output().unwrap();
            assert!(patch.status.success(), "generate {color} JPEG");
            let input = dir.join(&format!("{id}.psd"));
            let output = dir.file(&format!("{id}.pack"), "");
            std::fs::write(&input, document(1, &resource(id, &patch.stdout))).unwrap();
            let reply = send_job(&socket, &input, &output, 256, ImageFormat::Psd.as_byte() | RAW_PACK_FLAG);
            assert!(matches!(reply, Heard::Byte(SUCCEEDED)), "resource {id}");
            let pack = std::fs::read(output).unwrap();
            let (width, height, bgra, png) = flea::rawthumb::unpack_pak(&pack).unwrap();
            assert_eq!((width, height), (8, 8));
            let rgb = codecs.png.decode(png).unwrap();
            assert_eq!(rgb.channels, 3);
            assert!(rgb.pixels.as_chunks::<3>().0.iter().all(|p| p[0] > 245 && p[1] < 10 && p[2] < 10));
            assert!(bgra.as_chunks::<4>().0.iter().all(|p| p[2] > 245 && p[1] < 10 && p[0] < 10 && p[3] == 255));
        }
        finish_test_worker(socket, pid);
    }
}
