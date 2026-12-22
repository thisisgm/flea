use flea_airdrop::awdl::MacAddr;
use flea_airdrop::proto::archive::{
    compress::{Compressor, Encoder},
    cpio::{odc_header, odc_trailer, Entry},
    extract::{Allowed, Limits, RelPath, Rules},
    Unpacked, Unpacker,
};
use flea_airdrop::proto::{mdns, plist};
use flea_airdrop::radio::announce;

#[test]
fn valid_native_announcement_has_a_checked_fixed_envelope() {
    let mac = MacAddr([0x86, 8, 4, 0x8a, 0x2b, 0xf4]);
    let service = mdns::Service {
        addr: mac.link_local(),
        instance: "abcd12340000".into(),
        host: "loopback".into(),
        port: 8770,
        flags: mdns::RECEIVER_FLAGS,
    };
    let announcement = service.announcement();
    assert_eq!(
        mdns::Message::decode(&announcement).unwrap().answers.len(),
        4
    );
    let frame = announce::build(mac, service.addr, 1, &announcement).unwrap();
    assert_eq!(
        announce::validate(&frame, mac, service.addr),
        Some(announce::Content::Announcement(service.records()))
    );
    for idx in [0, 6, 12, 14, 17, 27, 32, 35, 36, 37, 38, 69, 71, 76, 80, 87] {
        let mut altered = frame.clone();
        altered[idx] ^= 1;
        assert_eq!(
            announce::validate(&altered, mac, service.addr),
            None,
            "{idx}"
        );
    }
}

#[test]
fn cpio_rejects_traversal_symlinks_hardlinks_and_excessive_sizes() {
    for entry in [
        file("../escaped", 0o100644, 1, 1),
        file("file", 0o120777, 1, 1),
        file("file", 0o100644, 2, 1),
        file("file", 0o100644, 1, 2048),
    ] {
        let stream = gzip(&entry, b"a");
        assert!(unpack(&stream, 1024).is_err(), "{entry:?}");
    }
    assert_eq!(
        RelPath::parse("e\u{301}.txt").unwrap().to_string(),
        "\u{e9}.txt"
    );
}

#[test]
fn gzip_requires_a_valid_footer_and_rejects_expansion_bombs() {
    let valid = gzip(&file("file", 0o100644, 1, 1), b"a");
    assert!(unpack(&valid, 1024).is_ok());
    assert!(unpack(&valid[..valid.len() - 1], 1024).is_err());
    let mut corrupt = valid.clone();
    let crc = corrupt.len() - 8;
    corrupt[crc] ^= 1;
    assert!(unpack(&corrupt, 1024).is_err());
    let large = vec![0; 4 << 20];
    let bomb = gzip(&file("file", 0o100644, 1, large.len() as u64), &large);
    assert!(unpack(&bomb, 8 << 20).is_err());
}

#[test]
fn mutated_binary_plist_inputs_stay_bounded() {
    let sample = plist::to_bytes(&plist::Value::Array(vec![
        plist::Value::String("AirDrop".into()),
        plist::Value::Integer(8770),
    ]));
    let limits = plist::Limits::default();
    for index in 0..sample.len() {
        for value in [0, 0x7f, 0x80, 0xff] {
            let mut mutated = sample.clone();
            mutated[index] = value;
            let _ = plist::from_bytes(&mutated, &limits);
        }
        assert!(plist::from_bytes(&sample[..index], &limits).is_err());
    }
}

fn file(name: &str, mode: u32, nlink: u32, size: u64) -> Entry {
    Entry {
        name: name.into(),
        mode,
        nlink,
        size,
        ino: 1,
        uid: 501,
        gid: 20,
        mtime: 0,
    }
}

fn gzip(entry: &Entry, payload: &[u8]) -> Vec<u8> {
    let mut raw = odc_header(entry);
    raw.extend_from_slice(payload);
    raw.extend(odc_trailer());
    let mut encoder = Encoder::new(Compressor::Gzip, flate2::Compression::default());
    let mut encoded = encoder.write(&raw);
    encoded.extend(encoder.finish());
    encoded
}

fn unpack(mut wire: &[u8], max_total: u64) -> Result<(), flea_airdrop::proto::archive::Error> {
    let limits = Limits {
        max_entries: 8,
        max_total,
    };
    let rules = Rules::new(
        vec![Allowed {
            path: RelPath::parse("file").unwrap(),
            is_directory: false,
            size: None,
        }],
        limits,
    );
    let mut unpacker = Unpacker::new(Compressor::Gzip, rules, &limits, 65536);
    loop {
        let (used, event) = unpacker.next(wire)?;
        wire = &wire[used..];
        if event == Some(Unpacked::Complete) || used == 0 && event.is_none() {
            return unpacker.finish();
        }
    }
}
