use super::*;
use crate::backend::testdir::TestDir;

const MODE_DIGITS: usize = HEADER_MODE.end - HEADER_MODE.start - 1;
const SIZE_DIGITS: usize = HEADER_SIZE.end - HEADER_SIZE.start - 1;
const CHECKSUM_DIGITS: usize = HEADER_CHECKSUM.end - HEADER_CHECKSUM.start - 2;

pub(super) fn member(name: &str, kind: u8, content: &[u8]) -> Vec<u8> {
    let mut header = [0; BLOCK];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[HEADER_MODE][..MODE_DIGITS].copy_from_slice(b"0000755");
    header[HEADER_SIZE][..SIZE_DIGITS]
        .copy_from_slice(format!("{:0SIZE_DIGITS$o}", content.len()).as_bytes());
    header[HEADER_CHECKSUM].fill(b' ');
    header[HEADER_TYPE] = kind;
    header[HEADER_MAGIC].copy_from_slice(b"ustar ");
    let checksum: u32 = header.iter().map(|&b| u32::from(b)).sum();
    header[HEADER_CHECKSUM][..CHECKSUM_DIGITS]
        .copy_from_slice(format!("{checksum:0CHECKSUM_DIGITS$o}").as_bytes());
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
    let long = format!("flea/locale/{}.json", "a".repeat(HEADER_NAME.len()));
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
    corrupt[b"flea/".len()] = b'x';
    assert!(extract(completed(corrupt).as_slice(), &stage, "flea").is_err());
    file.extend(member("flea/bin", b'0', b"overwrite"));
    assert!(extract(completed(file).as_slice(), &stage, "flea").is_err());
    assert_eq!(fs::read(stage.join("flea/bin")).unwrap(), b"payload");
}
