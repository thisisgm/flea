// A copy record with an optional digest for drives whose ctime can change independently of edits.
use crate::backend::copyfile::proof::{self, Proof, Readback};
use crate::backend::undo::ItemIdentity;
use std::fs::Metadata;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

// Device, inode, kind, length, mtime, flags, optional birth time, and ctime.
pub(super) const HEADER: usize = 73;

#[cfg(test)]
pub(super) fn encode(meta: &std::fs::Metadata, rel: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + rel.len());
    encode_into(&mut out, meta, rel, None);
    out
}

// The record bytes appended to a caller-held buffer, so the hot path encodes with no per-record Vec.
pub(super) fn encode_into(out: &mut Vec<u8>, meta: &Metadata, rel: &[u8], proof: Option<Proof>) {
    out.extend_from_slice(&meta.dev().to_le_bytes());
    out.extend_from_slice(&meta.ino().to_le_bytes());
    out.extend_from_slice(&(meta.mode() & 0o170000).to_le_bytes());
    out.extend_from_slice(&meta.len().to_le_bytes());
    out.extend_from_slice(&meta.mtime().to_le_bytes());
    out.extend_from_slice(&meta.mtime_nsec().to_le_bytes());
    let born = crate::backend::permissions::born_of(meta);
    let content = proof.map(Proof::recorded);
    let flags = u8::from(born.is_some()) | content.map_or(0, |(sparse, _)| if sparse { 4 } else { 2 });
    out.push(flags);
    let (seconds, nanos) = born.unwrap_or_default();
    out.extend_from_slice(&seconds.to_le_bytes());
    out.extend_from_slice(&nanos.to_le_bytes());
    out.extend_from_slice(&meta.ctime().to_le_bytes());
    out.extend_from_slice(&meta.ctime_nsec().to_le_bytes());
    out.extend_from_slice(rel);
    if let Some((_, digest)) = content {
        out.extend_from_slice(&digest);
    }
}

pub(super) struct Decoded {
    pub(super) dev: u64,
    ino: u64,
    pub(super) kind: u32,
    len: u64,
    mtime: (i64, i64),
    born: Option<(u64, u32)>,
    changed: (i64, i64),
    pub(super) rel: PathBuf,
    content: Option<Proof>,
}

pub(super) fn decode(bytes: &[u8]) -> Option<Decoded> {
    if bytes.len() < HEADER {
        return None;
    }
    let num = |range: std::ops::Range<usize>| -> Option<[u8; 8]> { bytes.get(range)?.try_into().ok() };
    let len = u64::from_le_bytes(num(20..28)?);
    let (rel, content) = match bytes[44] & !1 {
        0 => (&bytes[HEADER..], None),
        mode @ (2 | 4) => {
            let end = bytes.len().checked_sub(32)?;
            let digest = bytes.get(end..)?.try_into().ok()?;
            (bytes.get(HEADER..end)?, Some(Proof::from_record(len, mode == 4, digest)))
        }
        _ => return None,
    };
    Some(Decoded {
        dev: u64::from_le_bytes(num(0..8)?),
        ino: u64::from_le_bytes(num(8..16)?),
        kind: u32::from_le_bytes(bytes.get(16..20)?.try_into().ok()?),
        len,
        mtime: (i64::from_le_bytes(num(28..36)?), i64::from_le_bytes(num(36..44)?)),
        born: (bytes[44] & 1 != 0).then_some((
            u64::from_le_bytes(num(45..53)?),
            u32::from_le_bytes(bytes[53..57].try_into().ok()?),
        )),
        changed: (i64::from_le_bytes(num(57..65)?), i64::from_le_bytes(num(65..73)?)),
        rel: PathBuf::from(std::ffi::OsStr::from_bytes(rel)),
        content,
    })
}

impl Decoded {
    pub(super) fn identity(&self) -> ItemIdentity {
        ItemIdentity::from_parts(
            self.dev, self.ino, self.kind, self.len, self.mtime, self.changed, self.born,
        )
    }

    // The item the copy left, with its bytes. A later ctime is an edit, even where the old mtime was put back.
    pub(super) fn untouched(&self, now: &ItemIdentity, times: bool) -> bool {
        let was = self.identity();
        was.same_item(now) && (was.is_dir() || was.unedited(now) && !(times && now.changed_after(&was)))
    }

    // Old records still prove files on drives with reliable change times.
    pub(super) fn content_matches(
        &self, path: &Path, now: &ItemIdentity, times: bool, readback: Readback<'_>,
    ) -> io::Result<bool> {
        if self.kind != libc::S_IFREG {
            return Ok(true);
        }
        let Some(proof) = self.content else { return Ok(times) };
        match proof.verify_record(path, readback) {
            Ok(meta) => Ok(now.unedited(&ItemIdentity::record(&meta))),
            Err(error) if proof::is_mismatch(&error) => Ok(false),
            Err(error) => Err(error),
        }
    }
}
