use super::workdir::make_tree;
use std::fs;
use std::io::{self, BufReader, Read};
use std::ops::Range;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

const MAX_UNPACKED: u64 = 1 << 30;
const BLOCK: usize = 512;
const MAX_ENTRIES: usize = 8_192;
const MAX_LONG_NAME_BYTES: u64 = 4_096;
const PADDING_BUFFER_BYTES: usize = 8_192;
const HEADER_NAME: Range<usize> = 0..100;
const HEADER_MODE: Range<usize> = 100..108;
const HEADER_SIZE: Range<usize> = 124..136;
const HEADER_CHECKSUM: Range<usize> = 148..156;
const HEADER_TYPE: usize = 156;
const HEADER_MAGIC: Range<usize> = 257..263;
const HEADER_PREFIX: Range<usize> = 345..500;

pub(super) fn unpack(archive: fs::File, stage: &Path, root: &str) -> io::Result<()> {
    let mut gzip = Command::new("gzip")
        .arg("-dc")
        .env_remove("GZIP")
        .stdin(archive)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let pipe = gzip.stdout.take().ok_or_else(invalid)?;
    let result = extract(BufReader::new(pipe), stage, root);
    if result.is_err() {
        let _ = gzip.kill();
    }
    let status = gzip.wait()?;
    result?;
    if !status.success() {
        return Err(invalid());
    }
    Ok(())
}

fn invalid() -> io::Error {
    io::Error::other("invalid or unsafe Flea release archive")
}

// GNU tar writes regular entries and directories, plus LongLink for names over 100 bytes.
// Sample input: a 512-byte header for "flea/bin/flea", its padded contents, then two zero blocks.
fn extract(input: impl Read, stage: &Path, root: &str) -> io::Result<()> {
    let mut input = input.take(MAX_UNPACKED + 1);
    let mut long_name = None;
    for _ in 0..MAX_ENTRIES {
        let mut block = [0; BLOCK];
        input.read_exact(&mut block)?;
        if block == [0; BLOCK] {
            input.read_exact(&mut block)?;
            if block != [0; BLOCK] || long_name.is_some() {
                return Err(invalid());
            }
            return zero_padding(input);
        }
        let size = header_size(&block)?;
        if block[HEADER_TYPE] == b'L'
            && long_name.is_none()
            && field_text(&block[HEADER_NAME])? == "././@LongLink"
            && (1..=MAX_LONG_NAME_BYTES).contains(&size)
        {
            let mut name = vec![0; size as usize];
            input.read_exact(&mut name)?;
            long_name = Some(field_text(&name)?.to_owned());
        } else {
            let name = match long_name.take() {
                Some(long) => long,
                None => header_name(&block)?,
            };
            let kind = block[HEADER_TYPE];
            let path = member_path(stage, root, &name, kind == b'5')?;
            match kind {
                b'5' if size == 0 => make_tree(&path, 0o755)?,
                0 | b'0' if path != stage.join(root) => {
                    let mode = if octal(&block[HEADER_MODE])? & 0o111 == 0 {
                        0o644
                    } else {
                        0o755
                    };
                    make_tree(path.parent().ok_or_else(invalid)?, 0o755)?;
                    let mut file = fs::OpenOptions::new()
                        .create_new(true)
                        .mode(mode)
                        .write(true)
                        .open(path)?;
                    if io::copy(&mut (&mut input).take(size), &mut file)? != size {
                        return Err(invalid());
                    }
                }
                _ => return Err(invalid()),
            }
        }
        let padding = (BLOCK - size as usize % BLOCK) % BLOCK;
        input.read_exact(&mut block[..padding])?;
    }
    Err(invalid())
}

fn zero_padding(mut input: io::Take<impl Read>) -> io::Result<()> {
    let mut bytes = [0; PADDING_BUFFER_BYTES];
    while input.limit() > 0 {
        let size = input.read(&mut bytes)?;
        if size == 0 {
            return Ok(());
        }
        if bytes[..size].iter().any(|&byte| byte != 0) {
            return Err(invalid());
        }
    }
    Err(invalid())
}

// Sample input: a tar header with magic b"ustar " and size b"00000000003\0".
fn header_size(block: &[u8; BLOCK]) -> io::Result<u64> {
    if !matches!(&block[HEADER_MAGIC], b"ustar\0" | b"ustar ") {
        return Err(invalid());
    }
    let checksum: u64 = block[..HEADER_CHECKSUM.start]
        .iter()
        .chain(&block[HEADER_CHECKSUM.end..])
        .map(|b| u64::from(*b))
        .sum();
    if checksum + HEADER_CHECKSUM.len() as u64 * u64::from(b' ') != octal(&block[HEADER_CHECKSUM])?
    {
        return Err(invalid());
    }
    let size = octal(&block[HEADER_SIZE])?;
    (size <= MAX_UNPACKED).then_some(size).ok_or_else(invalid)
}

// Sample input: b"0000755\0".
fn octal(field: &[u8]) -> io::Result<u64> {
    let value = field_text(field)?.trim_matches(' ');
    u64::from_str_radix(value, 8).map_err(|_| invalid())
}

// Sample input: b"flea/bin/flea\0\0".
fn field_text(field: &[u8]) -> io::Result<&str> {
    let len = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    std::str::from_utf8(&field[..len]).map_err(|_| invalid())
}

// Sample input: a USTAR header with prefix b"flea/bin\0" and name b"flea\0".
fn header_name(block: &[u8; BLOCK]) -> io::Result<String> {
    let name = field_text(&block[HEADER_NAME])?;
    if &block[HEADER_MAGIC] == b"ustar\0" {
        let prefix = field_text(&block[HEADER_PREFIX])?;
        if !prefix.is_empty() {
            return Ok(format!("{prefix}/{name}"));
        }
    }
    Ok(name.to_owned())
}

// Sample input: stage "/tmp/stage", root "flea", name "flea/bin/", directory true.
fn member_path(
    stage: &Path,
    root: &str,
    name: &str,
    directory: bool,
) -> io::Result<std::path::PathBuf> {
    let name = if directory {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    if name.split('/').next() != Some(root)
        || name.split('/').any(|part| matches!(part, "" | "." | ".."))
        || name.chars().any(char::is_control)
    {
        return Err(invalid());
    }
    Ok(stage.join(name))
}

#[cfg(test)]
#[path = "archive_tests.rs"]
mod tests;
