use super::*;
use crate::backend::{imagesize, testdir::TestDir};
use std::io::Cursor;

fn put(dir: &TestDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn bmff(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = ((8 + body.len()) as u32).to_be_bytes().to_vec();
    b.extend_from_slice(kind);
    b.extend_from_slice(body);
    b
}

fn full_box(kind: &[u8; 4], ver: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut v = vec![ver, (flags >> 16) as u8, (flags >> 8) as u8, flags as u8];
    v.extend_from_slice(body);
    bmff(kind, &v)
}

fn push_id(out: &mut Vec<u8>, wide: bool, id: u32) {
    if wide {
        out.extend_from_slice(&id.to_be_bytes());
    } else {
        out.extend_from_slice(&(id as u16).to_be_bytes());
    }
}

fn infe(ver: u8, id: u32, flags: u32, kind: &[u8; 4]) -> Vec<u8> {
    let mut body = Vec::new();
    push_id(&mut body, ver == 3, id);
    body.extend_from_slice(&0u16.to_be_bytes());
    body.extend_from_slice(kind);
    body.push(0);
    full_box(b"infe", ver, flags, &body)
}

fn iref_entry(ver: u8, kind: &[u8; 4], from: u32, tos: &[u32]) -> Vec<u8> {
    let mut body = Vec::new();
    push_id(&mut body, ver == 1, from);
    body.extend_from_slice(&(tos.len() as u16).to_be_bytes());
    for &to in tos {
        push_id(&mut body, ver == 1, to);
    }
    bmff(kind, &body)
}

fn iinf_box(ver: u8, entries: &[Vec<u8>]) -> Vec<u8> {
    let mut body = Vec::new();
    push_id(&mut body, ver == 1, entries.len() as u32);
    for entry in entries {
        body.extend_from_slice(entry);
    }
    full_box(b"iinf", ver, 0, &body)
}

fn synth_heif(
    major: &[u8; 4],
    compat: &[&[u8; 4]],
    primary: u32,
    iinf: Option<Vec<u8>>,
    iref: Option<Vec<u8>>,
) -> Vec<u8> {
    let mut ftyp = major.to_vec();
    ftyp.extend_from_slice(&0u32.to_be_bytes());
    for brand in compat {
        ftyp.extend_from_slice(*brand);
    }
    let wide = primary > u32::from(u16::MAX);
    let mut pitm_body = Vec::new();
    push_id(&mut pitm_body, wide, primary);
    let mut ispe = 4000u32.to_be_bytes().to_vec();
    ispe.extend_from_slice(&3000u32.to_be_bytes());
    let mut ipma_body = 1u32.to_be_bytes().to_vec();
    push_id(&mut ipma_body, wide, primary);
    ipma_body.extend_from_slice(&[1, 1]);
    let mut iprp = bmff(b"ipco", &full_box(b"ispe", 0, 0, &ispe));
    iprp.extend_from_slice(&full_box(b"ipma", u8::from(wide), 0, &ipma_body));
    let mut meta = full_box(b"pitm", u8::from(wide), 0, &pitm_body);
    if let Some(b) = iinf {
        meta.extend_from_slice(&b);
    }
    if let Some(b) = iref {
        meta.extend_from_slice(&b);
    }
    meta.extend_from_slice(&bmff(b"iprp", &iprp));
    let mut file = bmff(b"ftyp", &ftyp);
    file.extend_from_slice(&full_box(b"meta", 0, 0, &meta));
    file
}

fn synth_tiff(little: bool, entries: &[(u16, u16, u32)], next_ifd: u32) -> Vec<u8> {
    let w16 = |v: u16| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let w32 = |v: u32| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let mut b = if little { b"II" } else { b"MM" }.to_vec();
    b.extend_from_slice(&w16(42));
    b.extend_from_slice(&w32(8));
    b.extend_from_slice(&w16(entries.len() as u16));
    for &(tag, kind, val) in entries {
        b.extend_from_slice(&w16(tag));
        b.extend_from_slice(&w16(kind));
        b.extend_from_slice(&w32(1));
        b.extend_from_slice(&w32(val));
    }
    b.extend_from_slice(&w32(next_ifd));
    b
}

fn png_chunk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut b = (payload.len() as u32).to_be_bytes().to_vec();
    b.extend_from_slice(kind);
    b.extend_from_slice(payload);
    b.extend_from_slice(&[0; 4]);
    b
}

fn exif_orientation_tiff(orientation: u16) -> Vec<u8> {
    let mut b = b"II".to_vec();
    b.extend_from_slice(&42u16.to_le_bytes());
    b.extend_from_slice(&8u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&0x0112u16.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&orientation.to_le_bytes());
    b.extend_from_slice(&0u16.to_le_bytes());
    b
}

fn synth_png(w: u32, h: u32, extra: &[&[u8]]) -> Vec<u8> {
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    for chunk in extra {
        b.extend_from_slice(chunk);
    }
    b
}

#[test]
fn tiff_photoshop_layers_tag_uses_full_jail_cap() {
    let d = TestDir::new("convert-pool-tiff-layers");
    let mp12 = 4000u64 * 3000 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES;
    let plain_bytes = synth_tiff(true, &[(256, 4, 4000), (257, 4, 3000)], 0);
    assert_eq!(image_bytes(&put(&d, "plain.tiff", &plain_bytes)), mp12);

    for (name, little) in [("layers-le.tiff", true), ("layers-be.tif", false)] {
        let tags = [(256, 4, 4000), (257, 4, 3000), (37724, 7, 128)];
        let path = put(&d, name, &synth_tiff(little, &tags, 0));
        assert_eq!(image_bytes(&path), sandbox::ADDRESS_SPACE_BYTES, "{name}");
        let hdr = imageformats::header(&path).unwrap();
        assert_eq!((hdr.width, hdr.height, hdr.orientation), (4000, 3000, 1));
    }
}

#[test]
fn heif_and_avif_top_level_count_and_sequence_brands() {
    let d = TestDir::new("convert-pool-heif");
    let mp12 = 4000u64 * 3000 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES;
    let cap = sandbox::ADDRESS_SPACE_BYTES;

    let one = iinf_box(0, &[infe(2, 1, 0, b"hvc1")]);
    let single = synth_heif(b"heic", &[b"mif1"], 1, Some(one), None);
    assert_eq!(image_bytes(&put(&d, "single.heic", &single)), mp12);

    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/backend/imageformats_fixtures/image-avif.avif");
    assert_eq!(
        image_bytes(&fixture),
        320 * 240 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES
    );

    // Realistic iPhone-style HEIC: primary grid + hidden hvc1 tiles + thmb + auxl + Exif/mime.
    let iphone_iinf = iinf_box(
        0,
        &[
            infe(2, 1, 1, b"hvc1"),
            infe(2, 2, 1, b"hvc1"),
            infe(2, 10, 0, b"grid"),
            infe(2, 11, 0, b"hvc1"),
            infe(2, 12, 0, b"hvc1"),
            infe(2, 13, 0, b"Exif"),
            infe(2, 14, 0, b"mime"),
        ],
    );
    let mut refs = iref_entry(0, b"dimg", 10, &[1, 2]);
    refs.extend_from_slice(&iref_entry(0, b"thmb", 11, &[10]));
    refs.extend_from_slice(&iref_entry(0, b"auxl", 12, &[10]));
    refs.extend_from_slice(&iref_entry(0, b"cdsc", 13, &[10]));
    refs.extend_from_slice(&iref_entry(0, b"cdsc", 14, &[10]));
    let iref = full_box(b"iref", 0, 0, &refs);
    let iphone = synth_heif(
        b"heic",
        &[b"mif1", b"miaf"],
        10,
        Some(iphone_iinf),
        Some(iref),
    );
    assert_eq!(image_bytes(&put(&d, "iphone.heic", &iphone)), mp12);

    // 32-bit item IDs (iinf v1, infe v3, iref v1).
    let wide_entries = [
        infe(3, 70_000, 0, b"hvc1"),
        infe(3, 70_001, 0, b"hvc1"),
        infe(3, 70_002, 0, b"Exif"),
    ];
    let wide_iinf = iinf_box(1, &wide_entries);
    let wide_iref = full_box(b"iref", 1, 0, &iref_entry(1, b"thmb", 70_001, &[70_000]));
    let wide = synth_heif(
        b"heic",
        &[b"mif1"],
        70_000,
        Some(wide_iinf),
        Some(wide_iref),
    );
    assert_eq!(image_bytes(&put(&d, "wide.heic", &wide)), mp12);

    // Scalable HEVC still (heis) scales when single-image and caps when multi-image.
    let heis1_iinf = iinf_box(0, &[infe(2, 1, 0, b"lhv1")]);
    let heis2_iinf = iinf_box(0, &[infe(2, 1, 0, b"lhv1"), infe(2, 2, 0, b"lhv1")]);
    let heis1 = synth_heif(b"heis", &[b"mif1"], 1, Some(heis1_iinf), None);
    let heis2 = synth_heif(b"heis", &[b"mif1"], 1, Some(heis2_iinf), None);
    assert_eq!(image_bytes(&put(&d, "heis1.heic", &heis1)), mp12);
    assert_eq!(image_bytes(&put(&d, "heis2.heic", &heis2)), cap);

    // Multi-still HEIC, unhidden dimg input, and missing iinf all cap at 2 GiB.
    let two_iinf = iinf_box(0, &[infe(2, 1, 0, b"hvc1"), infe(2, 2, 0, b"hvc1")]);
    let multi = put(
        &d,
        "multi.heic",
        &synth_heif(b"heic", &[b"mif1"], 1, Some(two_iinf), None),
    );
    let iden_iinf = iinf_box(0, &[infe(2, 1, 0, b"hvc1"), infe(2, 2, 0, b"iden")]);
    let dimg_iref = full_box(b"iref", 0, 0, &iref_entry(0, b"dimg", 2, &[1]));
    let unhidden = put(
        &d,
        "unhidden.heic",
        &synth_heif(b"heic", &[b"mif1"], 2, Some(iden_iinf), Some(dimg_iref)),
    );
    let no_iinf = put(
        &d,
        "no-iinf.heic",
        &synth_heif(b"heic", &[b"mif1"], 1, None, None),
    );
    for path in [&multi, &unhidden, &no_iinf] {
        assert_eq!(image_bytes(path), cap, "{}", path.display());
    }
    assert_eq!(
        imageformats::header(&no_iinf).map(|h| (h.width, h.height)),
        Some((4000, 3000))
    );

    // Every ISO 23008-12 sequence brand caps at 2 GiB whether major or compatible.
    let seq_brands: [&[u8; 4]; 6] = [b"avis", b"hevc", b"hevx", b"hevm", b"hevs", b"msf1"];
    for brand in seq_brands {
        let tag = std::str::from_utf8(brand).unwrap();
        let i1 = iinf_box(0, &[infe(2, 1, 0, b"hvc1")]);
        let i2 = iinf_box(0, &[infe(2, 1, 0, b"av01")]);
        let maj = synth_heif(brand, &[b"mif1"], 1, Some(i1), None);
        let cmp = synth_heif(b"mif1", &[brand], 1, Some(i2), None);
        assert_eq!(
            image_bytes(&put(&d, &format!("maj-{tag}.heic"), &maj)),
            cap,
            "major {tag}"
        );
        assert_eq!(
            image_bytes(&put(&d, &format!("cmp-{tag}.avif"), &cmp)),
            cap,
            "compat {tag}"
        );
    }
}

#[test]
fn apng_actl_uses_full_jail_cap_and_preserves_exif_orientation() {
    let d = TestDir::new("convert-pool-apng");
    let mp12 = 4000u64 * 3000 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES;
    let cap = sandbox::ADDRESS_SPACE_BYTES;
    let actl = png_chunk(b"acTL", &[0, 0, 0, 4, 0, 0, 0, 0]);
    let exif = png_chunk(b"eXIf", &exif_orientation_tiff(6));
    let idat = png_chunk(b"IDAT", &[0; 16]);
    let iend = png_chunk(b"IEND", &[]);

    let apng = put(
        &d,
        "anim.apng",
        &synth_png(4000, 3000, &[&actl, &idat, &iend]),
    );
    let exif_first_bytes = synth_png(4000, 3000, &[&exif, &actl, &idat, &iend]);
    let exif_first = put(&d, "exif-then-actl.apng", &exif_first_bytes);
    let actl_first = put(
        &d,
        "actl-then-exif.png",
        &synth_png(4000, 3000, &[&actl, &exif, &idat, &iend]),
    );

    assert_eq!(image_bytes(&apng), cap);
    for path in [&exif_first, &actl_first] {
        assert_eq!(image_bytes(path), cap, "{}", path.display());
        let (hdr, frames) = imageformats::header_and_frames(path).unwrap();
        assert_eq!((hdr.orientation, frames), (6, None), "{}", path.display());
    }
    assert_eq!(
        imagesize::png_orientation(&mut Cursor::new(exif_first_bytes)),
        Some(6)
    );

    let static_exif = put(
        &d,
        "static-exif.png",
        &synth_png(4000, 3000, &[&exif, &idat, &iend]),
    );
    let static_plain = put(
        &d,
        "static-plain.png",
        &synth_png(4000, 3000, &[&idat, &iend]),
    );
    let post_idat = put(
        &d,
        "post-idat.png",
        &synth_png(4000, 3000, &[&idat, &actl, &iend]),
    );
    assert_eq!(image_bytes(&static_exif), mp12);
    assert_eq!(
        imageformats::header_and_frames(&static_exif)
            .unwrap()
            .0
            .orientation,
        6
    );
    assert_eq!(image_bytes(&static_plain), mp12);
    assert_eq!(image_bytes(&post_idat), mp12);
}

#[test]
fn unreadable_and_unsupported_headers_use_full_jail_cap() {
    let d = TestDir::new("convert-pool-unknown");
    let cases = [
        put(
            &d,
            "big.tiff",
            b"II\x2b\x00\x08\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00",
        ),
        put(
            &d,
            "layered.psd",
            b"8BPS\x00\x01\x00\x00\x00\x00\x00\x00\x00\x03\x00\x00",
        ),
        put(&d, "photo.jxl", &[0xFF, 0x0A, 0x00, 0x00, 0x00, 0x00]),
        put(&d, "trunc.jpg", &[0xFF, 0xD8, 0xFF]),
    ];
    for path in &cases {
        assert_eq!(
            image_bytes(path),
            sandbox::ADDRESS_SPACE_BYTES,
            "{}",
            path.display()
        );
    }
}

#[test]
fn large_heic_photos_encode_three_at_a_time_and_other_batches_get_one_thread_each() {
    use crate::backend::printtool::Threads;
    let mp12 = 320 * 1024 * 1024;
    assert_eq!(image_slots("heic", 1, 0), (1, Threads::HeicEncoder));
    for count in [2, 4, 24] {
        let (workers, threads) = image_slots("heic", count, mp12);
        assert!((1..=3).contains(&workers), "{count} photos ran {workers} encoders at once");
        assert_eq!(threads, Threads::HeicEncoder);
    }
    assert_eq!(image_slots("heic", 24, u64::MAX).0, 1, "a photo past the memory plan runs alone");
    assert_eq!(image_slots("png", 1, 0), (1, Threads::ToolDefault));
    for format in ["png", "heic"] {
        let (workers, threads) = image_slots(format, 24, 1);
        assert_eq!(workers, available_cores().min(MAX_WORKERS));
        assert_eq!(threads, Threads::beside(workers), "{format}");
    }
    assert_eq!((Threads::beside(1), Threads::beside(2)), (Threads::ToolDefault, Threads::One));
}
