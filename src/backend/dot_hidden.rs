use crate::backend::regfile::open_if_regular_with_meta;
use crate::oflags::O_NOFOLLOW;
use foldhash::quality::RandomState;
use std::collections::HashSet;
use std::io::Read as _;
use std::os::fd::RawFd;
use std::path::Path;

pub(crate) const NAME: &str = ".hidden";
pub(crate) type Names = HashSet<Vec<u8>, RandomState>;
const LIMIT: u64 = 64 * 1024;

pub(crate) fn read_at(fd: RawFd) -> Option<Names> {
    read(Path::new(&format!("/proc/self/fd/{fd}")))
}

pub(crate) fn read(dir: &Path) -> Option<Names> {
    let path = dir.join(NAME);
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let (file, meta) = open_if_regular_with_meta(&path, O_NOFOLLOW).ok()?;
    let mut data = Vec::new();
    if meta.len() > LIMIT || file.take(LIMIT + 1).read_to_end(&mut data).ok()? as u64 > LIMIT {
        return None;
    }
    let names = parse(&data);
    (!names.is_empty()).then_some(names)
}

// Sample input: b"desktop.ini\r\nsub/file\nThumbs.db" hides desktop.ini and Thumbs.db.
fn parse(data: &[u8]) -> Names {
    data.split_inclusive(|&byte| byte == b'\n')
        .map(|line| {
            line.strip_suffix(b"\r\n")
                .or_else(|| line.strip_suffix(b"\n"))
                .unwrap_or(line)
        })
        .filter(|line| {
            !line.is_empty()
                && *line != b"."
                && *line != b".."
                && !line.contains(&b'/')
                && !line.contains(&0)
        })
        .map(<[u8]>::to_vec)
        .collect()
}
