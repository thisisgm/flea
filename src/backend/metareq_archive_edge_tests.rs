use super::*;
use crate::backend::imgthumb::zip_directory::Directory;

#[test]
fn mixed_slash_and_backslash_names_fall_back_to_bsdtar() {
    let mixed_file = build_zip(&[plain(b"d/a\\b.txt", b"hi")], &[], false);
    assert!(matches!(
        list_from_reader(&mixed_file, Cursor::new(&mixed_file), &mut || true),
        Outcome::Fallback
    ));

    let mixed_dos_dir = build_zip(
        &[ZipSpec {
            name: b"q/d\\",
            data: b"",
            flags: 0,
            made_by: 0x0014,
            ext_attr: 0,
            extra_cd: &[],
        }],
        &[],
        false,
    );
    assert!(matches!(
        list_from_reader(&mixed_dos_dir, Cursor::new(&mixed_dos_dir), &mut || true),
        Outcome::Fallback
    ));

    let mut late_names: Vec<Vec<u8>> = (0..70)
        .map(|i| format!("dir/file_{i:03}.txt").into_bytes())
        .collect();
    late_names.push(b"dir/late\\name.txt".to_vec());
    let late_specs: Vec<ZipSpec<'_>> = late_names.iter().map(|n| plain(n, b"x")).collect();
    let late_mixed = build_zip(&late_specs, &[], false);
    assert!(matches!(
        list_from_reader(&late_mixed, Cursor::new(&late_mixed), &mut || true),
        Outcome::Fallback
    ));

    let backslash_only = build_zip(
        &[ZipSpec {
            name: b"a\\b.txt",
            data: b"12",
            flags: 0,
            made_by: 0x0014,
            ext_attr: 0x20,
            extra_cd: &[],
        }],
        &[],
        false,
    );
    let Outcome::Ready(c) =
        list_from_reader(&backslash_only, Cursor::new(&backslash_only), &mut || true)
    else {
        panic!("backslash-only zip name must stay on fast path");
    };
    assert_eq!(c.names.len(), 1);
    assert_eq!(c.names[0].name, "a/b.txt");
    assert!(!c.names[0].is_dir);
}

#[test]
fn hostile_zip64_locator_with_max_offset_returns_fallback_without_panicking() {
    for bad_offset in [u64::MAX, u64::MAX - 10, u64::MAX - 55] {
        let mut crafted = Vec::new();
        crafted.extend_from_slice(b"PK\x03\x04");
        // 20-byte ZIP64 EOCD locator pointing at a huge untrusted offset.
        crafted.extend_from_slice(b"PK\x06\x07");
        crafted.extend_from_slice(&0u32.to_le_bytes());
        crafted.extend_from_slice(&bad_offset.to_le_bytes());
        crafted.extend_from_slice(&1u32.to_le_bytes());
        // 22-byte EOCD record.
        crafted.extend_from_slice(b"PK\x05\x06");
        crafted.extend_from_slice(&0u32.to_le_bytes());
        crafted.extend_from_slice(&u16::MAX.to_le_bytes());
        crafted.extend_from_slice(&u16::MAX.to_le_bytes());
        crafted.extend_from_slice(&u32::MAX.to_le_bytes());
        crafted.extend_from_slice(&u32::MAX.to_le_bytes());
        crafted.extend_from_slice(&0u16.to_le_bytes());
        assert_eq!(crafted.len(), 46);

        assert!(matches!(
            list_from_reader(&crafted, Cursor::new(&crafted), &mut || true),
            Outcome::Fallback
        ));
        let mut input = Input::new(Cursor::new(&crafted)).unwrap();
        assert!(Directory::read(&mut input).is_none());
    }
}
