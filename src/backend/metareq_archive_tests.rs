use super::*;
use crate::backend::archive::Formats;
use crate::backend::metareq::{bounded, read, ProbeKey};
use crate::backend::regfile::count_opens;
use crate::backend::testdir::TestDir;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct ZipSpec<'a> {
    name: &'a [u8],
    data: &'a [u8],
    flags: u16,
    made_by: u16,
    ext_attr: u32,
    extra_cd: &'a [u8],
}

fn plain<'a>(name: &'a [u8], data: &'a [u8]) -> ZipSpec<'a> {
    ZipSpec {
        name,
        data,
        flags: 0,
        made_by: 0x031e,
        ext_attr: 0o100644 << 16,
        extra_cd: &[],
    }
}

fn build_zip(specs: &[ZipSpec<'_>], prefix: &[u8], reverse_cd: bool) -> Vec<u8> {
    let mut out = prefix.to_vec();
    let mut cds: Vec<Vec<u8>> = Vec::with_capacity(specs.len());
    for s in specs {
        let local = (out.len() - prefix.len()) as u32;
        let len = s.data.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&s.flags.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(s.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(s.name);
        out.extend_from_slice(s.data);

        let mut cd = Vec::new();
        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&s.made_by.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&s.flags.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&len.to_le_bytes());
        cd.extend_from_slice(&len.to_le_bytes());
        cd.extend_from_slice(&(s.name.len() as u16).to_le_bytes());
        cd.extend_from_slice(&(s.extra_cd.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&s.ext_attr.to_le_bytes());
        cd.extend_from_slice(&local.to_le_bytes());
        cd.extend_from_slice(s.name);
        cd.extend_from_slice(s.extra_cd);
        cds.push(cd);
    }
    if reverse_cd {
        cds.reverse();
    }
    let cd_start = (out.len() - prefix.len()) as u32;
    let cd_bytes: Vec<u8> = cds.into_iter().flatten().collect();
    out.extend_from_slice(&cd_bytes);
    let count = specs.len() as u16;
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&(cd_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn build_zip64(count: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for i in 0..count {
        let name = format!("dir/file_{i:06}.txt");
        let nb = name.as_bytes();
        let local = out.len() as u64;
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(nb);

        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&0x031eu16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&3u32.to_le_bytes());
        cd.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&(0o100644u32 << 16).to_le_bytes());
        cd.extend_from_slice(&(local as u32).to_le_bytes());
        cd.extend_from_slice(nb);
    }
    let cd_start = out.len() as u64;
    let cd_size = cd.len() as u64;
    out.extend_from_slice(&cd);
    let eocd64_off = out.len() as u64;
    out.extend_from_slice(b"PK\x06\x06");
    out.extend_from_slice(&44u64.to_le_bytes());
    out.extend_from_slice(&45u16.to_le_bytes());
    out.extend_from_slice(&45u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(b"PK\x06\x07");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&eocd64_off.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&u16::MAX.to_le_bytes());
    out.extend_from_slice(&u16::MAX.to_le_bytes());
    out.extend_from_slice(&u32::MAX.to_le_bytes());
    out.extend_from_slice(&u32::MAX.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn a_plain_zip_lists_without_spawning_a_jailed_tool_and_opens_once() {
    let d = TestDir::new("metazipfast");
    let path = d.join("sample.zip");
    let bytes = build_zip(
        &[
            ZipSpec {
                name: b"sub/",
                data: b"",
                flags: 0,
                made_by: 0x031e,
                ext_attr: 0o040755 << 16,
                extra_cd: &[],
            },
            plain(b"sub/hello.txt", b"hello"),
            plain(b"root.txt", b"world!"),
        ],
        &[],
        false,
    );
    std::fs::write(&path, bytes).unwrap();
    let formats = Formats::from_tools(true, false);
    let ((meta, opens), spawns) =
        count_jail_spawns(|| count_opens(|| read(&path, false, false, Some(&formats))));
    assert_eq!(spawns, 0, "a plain zip must not spawn a jailed tool");
    assert_eq!(opens, 1, "the zip must be opened only once");
    assert!(!meta.archive_failed);
    assert_eq!((meta.entries, meta.unpacked), (3, 11));
    assert_eq!(
        meta.names,
        vec![
            Entry {
                name: "sub".to_string(),
                is_dir: true
            },
            Entry {
                name: "sub/hello.txt".to_string(),
                is_dir: false
            },
            Entry {
                name: "root.txt".to_string(),
                is_dir: false
            },
        ]
    );
}

#[test]
fn watchdog_disarm_wakes_immediately_without_waiting_for_its_budget() {
    let fired = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&fired);
    let watchdog = Watchdog::start(Duration::from_secs(86_400), move || {
        flag.store(true, Ordering::Relaxed);
    });
    assert!(!watchdog.disarm());
    assert!(!fired.load(Ordering::Relaxed));
}

#[test]
fn a_zip64_central_directory_over_4mb_streams_with_progress_and_honors_abort() {
    let bytes = build_zip64(70_000);
    assert!(bytes.len() > 6 * 1024 * 1024);
    let head = &bytes[..bytes.len().min(65_536)];
    let mut beats = 0usize;
    let Outcome::Ready(c) = list_from_reader(head, Cursor::new(&bytes), &mut || {
        beats += 1;
        true
    }) else {
        panic!("expected Ready for 70k zip64");
    };
    assert_eq!(c.entries, 70_000);
    assert_eq!(c.unpacked, 70_000 * 3);
    assert_eq!(c.names.len(), ARCHIVE_NAME_CAP);
    assert!(beats > 10, "expected per-chunk progress beats, got {beats}");

    let mut aborted_at = 0usize;
    let cancelled = list_from_reader(head, Cursor::new(&bytes), &mut || {
        aborted_at += 1;
        aborted_at < 3
    });
    assert!(matches!(cancelled, Outcome::Cancelled));
    assert_eq!(aborted_at, 3);
}

#[test]
fn bounded_probe_resets_silence_on_progress_beats_past_one_window() {
    let key = ProbeKey::Isolated("/zip-preview-silence-test".into());
    let out = bounded(key, Duration::from_millis(300), |active| {
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(120));
            assert!(active.beat());
        }
        Ok(Some(7usize))
    });
    assert_eq!(out, Some(7));
}

#[test]
fn zip_names_dirs_and_fallback_cases_match_bsdtar_rules() {
    let empty = build_zip(&[], &[], false);
    let Outcome::Ready(c) = list_from_reader(&empty, Cursor::new(&empty), &mut || true) else {
        panic!("empty zip must succeed");
    };
    assert_eq!((c.entries, c.unpacked, c.names.len()), (0, 0, 0));

    let mixed = build_zip(
        &[
            ZipSpec {
                name: b"dosdir",
                data: b"",
                flags: 0,
                made_by: 0x0014,
                ext_attr: 0x10,
                extra_cd: &[],
            },
            ZipSpec {
                name: b"ntfsfile",
                data: b"",
                flags: 0,
                made_by: 0x0a14,
                ext_attr: 0x10,
                extra_cd: &[],
            },
            ZipSpec {
                name: b"a\\b.txt",
                data: b"12",
                flags: 0,
                made_by: 0x0014,
                ext_attr: 0x20,
                extra_cd: &[],
            },
            ZipSpec {
                name: b"caf\x82.txt",
                data: b"1",
                flags: 0,
                made_by: 0x0014,
                ext_attr: 0,
                extra_cd: &[],
            },
            ZipSpec {
                name: b"cafe\xcc\x81.txt",
                data: b"1",
                flags: 0x0800,
                made_by: 0x031e,
                ext_attr: 0o100644 << 16,
                extra_cd: &[],
            },
            ZipSpec {
                name: b"cafe\xcc\x81.txt",
                data: b"1",
                flags: 0,
                made_by: 0x031e,
                ext_attr: 0o100644 << 16,
                extra_cd: &[],
            },
            plain(b"../up.txt", b"a"),
            plain(b"/abs.txt", b"bb"),
            plain(b"/", b""),
        ],
        &[],
        false,
    );
    let Outcome::Ready(c) = list_from_reader(&mixed, Cursor::new(&mixed), &mut || true) else {
        panic!("mixed zip must succeed");
    };
    assert_eq!((c.entries, c.unpacked), (9, 8));
    let got: Vec<(&str, bool)> = c
        .names
        .iter()
        .map(|e| (e.name.as_str(), e.is_dir))
        .collect();
    assert_eq!(
        got,
        vec![
            ("dosdir", true),
            ("ntfsfile", false),
            ("a/b.txt", false),
            ("caf\\202.txt", false),
            ("caf\u{00e9}.txt", false),
            ("cafe\u{0301}.txt", false),
            ("../up.txt", false),
            ("/abs.txt", false),
        ]
    );

    let mut bad_lfh = build_zip(&[plain(b"a.txt", b"hi")], &[], false);
    bad_lfh[..4].copy_from_slice(b"XXXX");
    let sfx = build_zip(&[plain(b"a.txt", b"hi")], b"\x7fELFstub", false);
    let reversed = build_zip(&[plain(b"a.txt", b"1"), plain(b"b.txt", b"2")], &[], true);
    let symlink = build_zip(
        &[ZipSpec {
            name: b"l",
            data: b"t",
            flags: 0,
            made_by: 0x031e,
            ext_attr: 0o120777 << 16,
            extra_cd: &[],
        }],
        &[],
        false,
    );
    let upath = build_zip(
        &[ZipSpec {
            name: b"a.txt",
            data: b"1",
            flags: 0,
            made_by: 0x031e,
            ext_attr: 0,
            extra_cd: &[0x75, 0x70, 5, 0, 1, 0, 0, 0, 0],
        }],
        &[],
        false,
    );
    let strong_enc = build_zip(
        &[ZipSpec {
            name: b"a.txt",
            data: b"1",
            flags: 0x0041,
            made_by: 0x031e,
            ext_attr: 0,
            extra_cd: &[],
        }],
        &[],
        false,
    );
    let empty_name = build_zip(&[plain(b"", b"1")], &[], false);
    for case in [
        bad_lfh, sfx, reversed, symlink, upath, strong_enc, empty_name,
    ] {
        assert!(matches!(
            list_from_reader(&case, Cursor::new(&case), &mut || true),
            Outcome::Fallback
        ));
    }
}

#[path = "metareq_archive_edge_tests.rs"]
mod edge_tests;
