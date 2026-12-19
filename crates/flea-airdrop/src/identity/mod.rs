use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use sha2::{Digest, Sha256};

pub mod apple;
mod selfsigned;
pub use selfsigned::Identity;
mod keyring;
mod xml;

const MAX_RECORD: u64 = 256 * 1024;

#[derive(Debug)]
pub struct Record {
    pub account: String,
    pub hashes: BTreeSet<String>,
}

pub struct AppleIdentity {
    pub tls: Identity,
    pub record: Vec<u8>,
}

impl AppleIdentity {
    pub fn resolve(dir: &Path) -> io::Result<Option<Self>> {
        if let Some(parts) = keyring::read()? {
            return Self::new(&parts.cert, &parts.key, parts.record).map(Some);
        }
        let cert = match read_bounded(&dir.join("certificate.pem"), 32768) {
            Ok(cert) => cert,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let key = zeroize::Zeroizing::new(read_bounded(&dir.join("key.pem"), 32768)?);
        let record = read_bounded(&dir.join("record.bin"), MAX_RECORD)?;
        Self::new(&cert, &key, record).map(Some)
    }

    fn new(cert: &[u8], key: &[u8], record: Vec<u8>) -> io::Result<Self> {
        Ok(Self {
            tls: Identity::from_pem(cert, key)?,
            record,
        })
    }
}

pub fn read_bounded(path: &Path, maximum: u64) -> io::Result<Vec<u8>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Expected a regular file."));
    }
    let mut bytes = Vec::new();
    file.take(maximum + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > maximum {
        return Err(io::Error::other("Identity file exceeds size limit."));
    }
    Ok(bytes)
}

pub fn known_senders(path: &Path) -> io::Result<BTreeSet<String>> {
    let bytes = read_bounded(path, MAX_RECORD)?;
    let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
    Ok(text
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let normalized = line.to_ascii_lowercase();
            if is_hash(&normalized) {
                return Some(normalized);
            }
            let identifier = if normalized.contains('@') {
                normalized
            } else {
                normalized
                    .chars()
                    .filter(|ch| ch.is_ascii_digit() || *ch == '+')
                    .collect()
            };
            (!identifier.is_empty()).then(|| format!("{:x}", Sha256::digest(identifier.as_bytes())))
        })
        .collect())
}

pub fn is_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn is_contact(
    record: Option<&Record>,
    account: Option<&str>,
    known: &BTreeSet<String>,
) -> bool {
    record.zip(account).is_some_and(|(record, account)| {
        !account.is_empty() && record.account == account && !record.hashes.is_disjoint(known)
    })
}
