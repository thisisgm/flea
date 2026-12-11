use super::*;
use crate::backend::testdir::TestDir;

pub(super) fn member(name: &str, kind: u8, content: &[u8]) -> Vec<u8> {
    let mut header = [0; BLOCK];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..107].copy_from_slice(b"0000755");
    header[124..135].copy_from_slice(format!("{:011o}", content.len()).as_bytes());
    header[148..156].fill(b' ');
    header[156] = kind;
    header[257..263].copy_from_slice(b"ustar ");
    let checksum: u32 = header.iter().map(|&b| u32::from(b)).sum();
    header[148..154].copy_from_slice(format!("{checksum:06o}").as_bytes());
    let mut bytes = header.to_vec();
    bytes.extend(content);
    bytes.resize(bytes.len().next_multiple_of(BLOCK), 0);
    bytes
}

pub(super) fn completed(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.extend([0; 2 * BLOCK]);
    bytes
}

#[test]
fn update_archive_rejects_traversal_links_and_special_files() {
    let root = TestDir::new("update-archive");
    let stage = root.dir("stage");
    for (path, kind) in [
        ("flea/../escape", b'0'),
        ("/flea/program", b'0'),
        ("flea//program", b'0'),
        ("other/program", b'0'),
        ("flea/symlink", b'2'),
        ("flea/hardlink", b'1'),
        ("flea/device", b'3'),
    ] {
        let payload = completed(member(path, kind, b""));
        assert!(
            extract(payload.as_slice(), &stage, "flea").is_err(),
            "{path}"
        );
    }
    assert!(!root.join("escape").exists());
    assert!(stage.read_dir().unwrap().next().is_none());
}

#[test]
fn update_archive_supports_gnu_long_names_and_requires_a_complete_stream() {
    let root = TestDir::new("update-archive");
    let stage = root.dir("stage");
    let long = format!("flea/locale/{}.json", "a".repeat(100));
    let mut name = long.as_bytes().to_vec();
    name.push(0);
    let mut data = member("././@LongLink", b'L', &name);
    data.extend(member("flea/truncated", b'0', b"locale data"));
    assert!(extract(data.as_slice(), &stage, "flea").is_err());
    let stage = root.dir("complete");
    assert!(extract(completed(data).as_slice(), &stage, "flea").is_ok());
    assert_eq!(fs::read(stage.join(long)).unwrap(), b"locale data");
}

#[test]
fn update_archive_rejects_duplicate_files_and_corrupt_headers() {
    let root = TestDir::new("update-archive");
    let stage = root.dir("stage");
    let mut file = member("flea/bin", b'0', b"payload");
    let mut corrupt = file.clone();
    corrupt[0] = b'x';
    assert!(extract(completed(corrupt).as_slice(), &stage, "flea").is_err());
    file.extend(member("flea/bin", b'0', b"overwrite"));
    assert!(extract(completed(file).as_slice(), &stage, "flea").is_err());
    assert_eq!(fs::read(stage.join("flea/bin")).unwrap(), b"payload");
}
