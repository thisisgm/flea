use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const MAX_BYTES: usize = 64 << 10;

pub(crate) fn open(path: &Path, flags: libc::c_int) -> io::Result<File> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC | flags)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Expected a regular config file."));
    }
    Ok(file)
}

pub(crate) fn check_size(bytes: usize) -> io::Result<()> {
    if bytes > MAX_BYTES {
        return Err(io::Error::other("Config file exceeds 64 KiB."));
    }
    Ok(())
}

pub(crate) fn read(file: File) -> io::Result<String> {
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    check_size(bytes.len())?;
    String::from_utf8(bytes).map_err(io::Error::other)
}

pub(crate) fn read_text(path: &Path) -> io::Result<String> {
    read(open(path, 0)?)
}
