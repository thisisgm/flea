// Parallel .tar.xz and .txz reading through bsdtar --use-compress-program and xz -T.
use super::Formats;
use crate::oflags::O_NONBLOCK;
use flea::bytename::ExactText as _;
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};

pub(crate) const USE_COMPRESS_PROGRAM: &str = "--use-compress-program";
const MAX_THREADS: usize = 8;
const MIN_MEMLIMIT_MIB: u64 = 64;
// Below this size libarchive finishes a single block faster than spawning xz.
pub(crate) const SMALL_XZ_BYTES: u64 = 128 * 1024;
const XZ_MAGIC: [u8; 6] = [0xFD, b'7', b'z', b'X', b'Z', 0x00];
// Valid empty .xz stream (`printf '' | xz -c`) used once to confirm threaded decompression flags.
const EMPTY_XZ: &[u8] = &[
    0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00, 0x00, 0x04,
    0xe6, 0xd6, 0xb4, 0x46, 0x00, 0x00, 0x00, 0x00,
    0x1c, 0xdf, 0x44, 0x21, 0x1f, 0xb6, 0xf3, 0x7d,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x04, 0x59, 0x5a,
];

pub(crate) fn is_xz_tar(archive: &Path) -> bool {
    let name = archive.to_string_lossy().to_lowercase();
    name.ends_with(".tar.xz") || name.ends_with(".txz")
}

// bsdtar splits the command on spaces and reads quotes and backslashes as shell words do, so a path holding one is refused.
fn is_plain_path(xz: &str) -> bool {
    !xz.is_empty() && !xz.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\'' | '"' | '\\'))
}

pub(crate) fn command_for(xz: &str, cores: usize, avail_mem: Option<u64>) -> Option<String> {
    if cores <= 1 || !is_plain_path(xz) {
        return None;
    }
    let threads = cores.min(MAX_THREADS);
    let cap = crate::backend::sandbox::ADDRESS_SPACE_BYTES;
    let limit_mib = (avail_mem.map_or(cap, |m| m.min(cap)) / 2) / (1024 * 1024);
    if limit_mib < MIN_MEMLIMIT_MIB {
        return None;
    }
    Some(format!("{xz} -dc -qq -T{threads} --memlimit-mt-decompress={limit_mib}MiB"))
}

// Asked once per path: an xz too old for the threaded options fails here, not in the middle of an extract.
fn supports_mt(xz: &str) -> bool {
    static SUPPORTED: Mutex<BTreeMap<String, bool>> = Mutex::new(BTreeMap::new());
    let mut asked = SUPPORTED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = asked.get(xz) {
        return *known;
    }
    let supported = probe_mt(xz);
    asked.insert(xz.to_string(), supported);
    supported
}

fn probe_mt(xz: &str) -> bool {
    let Ok(mut child) = Command::new(xz)
        .args(["-dc", "-qq", "-T2", "--memlimit-mt-decompress=64MiB"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take()
        && stdin.write_all(EMPTY_XZ).is_err()
    {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    }
    child.wait_with_output().is_ok_and(|out| out.status.success() && out.stdout.is_empty())
}

// Only a regular .xz file of some size that ends where its last stream ends, and holds more than one block, gains from xz.
// A cut file or one with bytes after the end stays with bsdtar, whose listing and words then never change.
pub(crate) fn file_allows_xz(archive: &Path) -> bool {
    let Ok(mut file) = OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(archive) else {
        return false;
    };
    let Ok(meta) = file.metadata() else { return false };
    let len = meta.len();
    if !meta.is_file() || len < SMALL_XZ_BYTES {
        return false;
    }
    let mut magic = [0u8; 6];
    if file.read_exact(&mut magic).is_err() || magic != XZ_MAGIC {
        return false;
    }
    let mut tail = [0u8; 64];
    if file.seek(SeekFrom::End(-64)).is_err() || file.read_exact(&mut tail).is_err() || &tail[62..] != b"YZ" {
        return false;
    }
    !is_single_block_xz(&tail, len)
}

// The last 64 bytes prove a single-stream, single-block .xz (whose index is <= 28 bytes);
// libarchive decodes one block faster in-process without external pipe overhead.
fn is_single_block_xz(tail: &[u8; 64], len: u64) -> bool {
    let backward = u32::from_le_bytes([tail[56], tail[57], tail[58], tail[59]]);
    let index_size = (u64::from(backward) + 1) * 4;
    if index_size > 52 {
        return false;
    }
    let index = &tail[52 - index_size as usize..52];
    // A zero marks the index, then comes the number of blocks and the first block's length without padding.
    match (index[0], index[1]) {
        (0, 0) => true,
        (0, 1) => decode_vli(&index[2..])
            .filter(|unpadded| *unpadded <= len)
            .is_some_and(|unpadded| unpadded.next_multiple_of(4) + index_size + 24 == len),
        _ => false,
    }
}

fn decode_vli(bytes: &[u8]) -> Option<u64> {
    let mut val = 0u64;
    for (i, &b) in bytes.iter().take(9).enumerate() {
        val |= u64::from(b & 0x7f) << (i * 7);
        if b & 0x80 == 0 {
            return Some(val);
        }
    }
    None
}

pub(crate) fn program(xz: Option<&str>, archive: &Path) -> Option<String> {
    if !is_xz_tar(archive) {
        return None;
    }
    let xz = xz?;
    if !file_allows_xz(archive) {
        return None;
    }
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let mem = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| crate::backend::archiveops::listfile::parse_mem_available(&text));
    let cmd = command_for(xz, cores, mem)?;
    supports_mt(xz).then_some(cmd)
}

pub(crate) fn bsdtar_extract(bsdtar: &str, xz: Option<&str>, archive: &Path, dest: &Path) -> Vec<String> {
    let mut argv = vec![bsdtar.to_string(), "-x".to_string()];
    if let Some(cmd) = program(xz, archive) {
        argv.push(USE_COMPRESS_PROGRAM.to_string());
        argv.push(cmd);
    }
    argv.extend([
        "-f".to_string(),
        archive.exact_text().to_string(),
        "-C".to_string(),
        dest.exact_text().to_string(),
    ]);
    argv
}

pub(crate) fn bsdtar_list(bsdtar: &str, xz: Option<&str>, archive: &Path) -> Vec<String> {
    let mut argv = vec![bsdtar.to_string(), "-t".to_string(), "-v".to_string()];
    if let Some(cmd) = program(xz, archive) {
        argv.push(USE_COMPRESS_PROGRAM.to_string());
        argv.push(cmd);
    }
    argv.extend(["-f".to_string(), archive.exact_text().to_string()]);
    argv
}

pub(crate) fn strip_program(argv: &[String]) -> Option<Vec<String>> {
    let at = argv.iter().position(|arg| arg == USE_COMPRESS_PROGRAM)?;
    let mut plain = Vec::with_capacity(argv.len().saturating_sub(2));
    plain.extend_from_slice(&argv[..at]);
    if at + 2 <= argv.len() {
        plain.extend_from_slice(&argv[at + 2..]);
    }
    Some(plain)
}

// The tools to list with again when an argv that named the parallel xz failed; None when bsdtar already read alone.
pub(crate) fn without_program(formats: &Formats, argv: &[String]) -> Option<Formats> {
    strip_program(argv)?;
    Some(Formats::with_tools(formats.bsdtar.clone(), formats.seven_zip.clone()))
}

// Sample: "bsdtar: Error opening archive: Can't initialize filter; unable to run program "/usr/bin/xz -dc"" when xz cannot start.
// xz gives only its own layer, so a .tar.gz packed again as .xz reads "Unrecognized archive format" until bsdtar reads it alone.
const PROGRAM_FAILURES: [&str; 4] =
    ["Child process exited", "Can't launch external program", "unable to run program", "Unrecognized archive format"];

pub(crate) fn is_program_failure(message: &str) -> bool {
    PROGRAM_FAILURES.iter().any(|said| message.contains(said))
}

// Clear a partial stage before falling back to plain bsdtar, restoring write bits on read-only dirs.
pub(crate) fn reset_stage(staged: &Path) -> std::io::Result<()> {
    if let Err(err) = std::fs::remove_dir_all(staged)
        && err.kind() != ErrorKind::NotFound
    {
        make_dirs_writable(staged);
        std::fs::remove_dir_all(staged)?;
    }
    std::fs::create_dir(staged)
}

fn make_dirs_writable(dir: &Path) {
    if let Ok(meta) = dir.symlink_metadata()
        && meta.is_dir()
    {
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                make_dirs_writable(&entry.path());
            }
        }
    }
}

#[cfg(test)]
#[path = "archivexz_tests.rs"]
mod tests;
