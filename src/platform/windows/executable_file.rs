//! Windows safe file creation/rename/exchange helpers matching `executable_file`.
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

pub fn write(path: &Path, bytes: &[u8], _mode: u32) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

pub fn copy_new(path: &Path, from: &mut impl Read, length: u64, _mode: u32) -> io::Result<u64> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let mut limited = from.take(length);
    let written = io::copy(&mut limited, &mut file)?;
    file.sync_all()?;
    Ok(written)
}

pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "target exists"));
    }
    fs::rename(from, to)
}

pub fn exchange(one: &Path, other: &Path) -> io::Result<bool> {
    if other.exists() {
        let backup = other.with_extension("flea-swap-bak");
        let _ = fs::remove_file(&backup);
        fs::rename(other, &backup)?;
        match fs::rename(one, other) {
            Ok(()) => {
                let _ = fs::rename(&backup, one);
                Ok(true)
            }
            Err(e) => {
                let _ = fs::rename(&backup, other);
                Err(e)
            }
        }
    } else {
        fs::rename(one, other)?;
        Ok(false)
    }
}
