// Wire format constants and identity/name encoding helpers for copy-list manifests.
use crate::backend::undo::ItemIdentity;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

// The first record: these eight bytes, the count of files, then the folder most sources share.
pub(super) const MAGIC: &[u8; 8] = b"fleacp01";
pub(super) const WORD: usize = 8;
// A record's length word comes before its bytes, and again after them.
pub(in super::super) const FRAMING: u64 = 16;
pub(in super::super) const COUNT_AT: u64 = 16;
// Eight words, then a byte that says whether a birth time follows, its seconds and its nanoseconds.
pub(in super::super) const ID_BYTES: usize = 8 * WORD + 1 + WORD + 4;

pub(super) fn put_identity(out: &mut Vec<u8>, id: &ItemIdentity) {
    let (dev, ino, kind, len, mtime, changed, born) = id.to_parts();
    for word in [
        dev,
        ino,
        u64::from(kind),
        len,
        mtime.0 as u64,
        mtime.1 as u64,
        changed.0 as u64,
        changed.1 as u64,
    ] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    let (seconds, nanos) = born.unwrap_or_default();
    out.push(u8::from(born.is_some()));
    out.extend_from_slice(&seconds.to_le_bytes());
    out.extend_from_slice(&nanos.to_le_bytes());
}

pub(super) fn word(bytes: &[u8], index: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes
            .get(index * WORD..(index + 1) * WORD)?
            .try_into()
            .ok()?,
    ))
}

pub(super) fn identity(bytes: &[u8]) -> Option<ItemIdentity> {
    let at = |index| word(bytes, index);
    let born = bytes.get(8 * WORD..ID_BYTES)?;
    let nanos = u32::from_le_bytes(born[1 + WORD..].try_into().ok()?);
    let born = (born[0] == 1).then_some((word(&born[1..], 0)?, nanos));
    Some(ItemIdentity::from_parts(
        at(0)?,
        at(1)?,
        u32::try_from(at(2)?).ok()?,
        at(3)?,
        (at(4)? as i64, at(5)? as i64),
        (at(6)? as i64, at(7)? as i64),
        born,
    ))
}

pub(super) fn decode_name(bytes: &[u8]) -> Option<(&std::ffi::OsStr, &[u8])> {
    let names = bytes.get(2 * ID_BYTES + 4..)?;
    let len = u32::from_le_bytes(bytes[2 * ID_BYTES..2 * ID_BYTES + 4].try_into().ok()?) as usize;
    let (name, from) = (names.get(..len)?, names.get(len..)?);
    // A name never leaves the folder the copy landed in, whatever the file says.
    if name.is_empty() || name == b".." || name == b"." || name.contains(&b'/') {
        return None;
    }
    Some((std::ffi::OsStr::from_bytes(name), from))
}

pub(super) fn decode_paths<'a>(
    base: &Path,
    bytes: &'a [u8],
) -> Option<(&'a std::ffi::OsStr, PathBuf)> {
    let (name, from) = decode_name(bytes)?;
    let from = if from.is_empty() {
        base.join(name)
    } else {
        PathBuf::from(std::ffi::OsStr::from_bytes(from))
    };
    Some((name, from))
}
