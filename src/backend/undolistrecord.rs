// How a list of copied files is written, read back and told of a move, one framed record a file.
use super::{guard, hold, lists_in, make_folder, meet, step_of, ListHold, FOLDERS};
use crate::backend::manifestdir::current_uid;
use crate::backend::opsreq::destdir::spelled;
use crate::backend::trashmanifest::{Manifest, Reader};
use crate::backend::undo::{copied_as, nonce_high_once, ItemIdentity, Step};
use crate::backend::undorebase::RebaseMap;
use crate::error::FleaError;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

// The first record: these eight bytes, the count of files, then the folder most sources share.
const MAGIC: &[u8; 8] = b"fleacp01";
const WORD: usize = 8;
// A record's length word comes before its bytes, and again after them.
pub(super) const FRAMING: u64 = 16;
pub(super) const COUNT_AT: u64 = 16;
// Eight words, then a byte that says whether a birth time follows, its seconds and its nanoseconds.
pub(super) const ID_BYTES: usize = 8 * WORD + 1 + WORD + 4;

fn put_identity(out: &mut Vec<u8>, id: &ItemIdentity) {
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

fn word(bytes: &[u8], index: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes
            .get(index * WORD..(index + 1) * WORD)?
            .try_into()
            .ok()?,
    ))
}

fn identity(bytes: &[u8]) -> Option<ItemIdentity> {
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

pub(super) struct Open {
    pub(super) manifest: Manifest,
    pub(super) path: PathBuf,
    pub(super) nonce: u64,
    base: PathBuf,
    pub(super) count: u64,
    pub(super) held: ListHold,
}

impl Open {
    pub(super) fn create(history: &Path, base: &Path) -> Result<Open, String> {
        // The list outlives a source folder held by descriptor, so it keeps the name that folder was shown under.
        let base = &*spelled(base);
        let folder = make_folder(history).map_err(|e| e.to_string())?;
        let held = hold(&folder).ok_or("its folder could not be locked")?;
        meet(&folder);
        let nonce = (u64::from(nonce_high_once()) << 32) | u64::from(nonce_high_once());
        let path = folder.join(format!("{nonce:016x}"));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| e.to_string())?;
        let mut open = Open {
            manifest: Manifest::over(file, 0),
            path,
            nonce,
            base: base.to_path_buf(),
            count: 0,
            held,
        };
        let head = [&MAGIC[..], &[0; WORD], base.as_os_str().as_bytes()].concat();
        open.append(&[head]).inspect_err(|_| open.discard())?;
        Ok(open)
    }

    pub(super) fn append(&mut self, records: &[Vec<u8>]) -> Result<(), String> {
        let records: Vec<&[u8]> = records.iter().map(Vec::as_slice).collect();
        self.manifest.append_all_labelled("undo list", &records)
    }

    // Sample output: two identities, the name's length, the name, and the source when it is not base/name.
    pub(super) fn record(&self, step: &Step) -> Vec<u8> {
        let mut out = Vec::new();
        if let Step::Copied {
            from,
            to,
            source,
            created,
            ..
        } = step
        {
            let (name, from) = (to.file_name().unwrap_or_default(), spelled(from));
            put_identity(&mut out, source);
            put_identity(&mut out, created);
            out.extend_from_slice(&(name.len() as u32).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            if from.parent() != Some(&self.base) || from.file_name() != Some(name) {
                out.extend_from_slice(from.as_os_str().as_bytes());
            }
        }
        out
    }

    pub(super) fn step(&self, dest: &Path) -> std::io::Result<Step> {
        Ok(step_of(
            &self.path,
            dest,
            ItemIdentity::record(&self.manifest.file().metadata()?),
            self.nonce,
        ))
    }

    pub(super) fn discard(&self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

// One list read back, a step at a time from either end.
pub(crate) struct List {
    reader: Reader,
    first: u64,
    at: u64,
    end: u64,
    base: PathBuf,
    dest: PathBuf,
    rename_fat: bool,
    pub(crate) count: usize,
}

fn unread(dest: &Path) -> FleaError {
    FleaError {
        where_: "undo".into(),
        path: dest.to_string_lossy().into(),
        msg: "the record of this copy could not be read".into(),
    }
}

#[derive(Debug)]
pub(crate) struct ListError {
    pub(crate) error: FleaError,
    pub(crate) transient: bool,
}

impl ListError {
    fn read(dest: &Path, error: io::Error) -> Self {
        let permanent = matches!(error.kind(), ErrorKind::NotFound | ErrorKind::InvalidData | ErrorKind::UnexpectedEof | ErrorKind::NotADirectory | ErrorKind::IsADirectory)
            || error.raw_os_error() == Some(libc::ELOOP);
        Self { error: unread(dest), transient: !permanent }
    }

    fn damaged(dest: &Path) -> Self {
        Self { error: unread(dest), transient: false }
    }
}

// The user owns the list and a move can rewrite identities in it without changing its length.
fn open_list(path: &Path) -> io::Result<Manifest> {
    if !path.symlink_metadata()?.is_file() {
        return Err(ErrorKind::InvalidData.into());
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(crate::oflags::O_NOFOLLOW | crate::oflags::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != current_uid() {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(Manifest::over(file, meta.len()))
}

impl List {
    pub(crate) fn open(step: &Step) -> Result<Self, FleaError> {
        Self::open_checked(step).map_err(|error| error.error)
    }

    pub(crate) fn open_checked(step: &Step) -> Result<Self, ListError> {
        let Step::Copied { from, to, source, created, rename_fat, .. } = step else {
            return Err(ListError::damaged(Path::new("")));
        };
        let read = |error| ListError::read(to, error);
        let damaged = || ListError::damaged(to);
        let manifest = open_list(from).map_err(|error| {
            if error.kind() == ErrorKind::NotFound {
                return ListError {
                    error: FleaError {
                        msg: "That operation was too large to undo.".into(),
                        path: String::new(),
                        ..unread(to)
                    },
                    transient: false,
                };
            }
            read(error)
        })?;
        let meta = manifest.file().metadata().map_err(read)?;
        if ItemIdentity::record(&meta).parts() != source.parts() || source.to_parts().3 != manifest.len() {
            return Err(damaged());
        }
        let (mut reader, mut first) = (manifest.records().reader(), 0);
        let head = reader.read_next(&mut first).map_err(read)?
            .filter(|head| head.starts_with(MAGIC)).ok_or_else(damaged)?;
        let full_count = word(&head, 1).and_then(|word| usize::try_from(word).ok())
                .ok_or_else(damaged)?;
        let (end, count) = if created == source {
            (manifest.len(), full_count)
        } else {
            let (_, _, _, end, (count, nanos), changed, _) = created.to_parts();
            let count = usize::try_from(count).map_err(|_| damaged())?;
            if !source.same_item(created) || changed != (0, 0) || nanos != 0
                || end <= first || end >= manifest.len() || count == 0 || count >= full_count
            {
                return Err(damaged());
            }
            (end, count)
        };
        let reader = manifest.range(first, end).map_err(|_| damaged())?.reader();
        let base = PathBuf::from(std::ffi::OsStr::from_bytes(&head[2 * WORD..]));
        Ok(Self { reader, first, at: first, end, base, dest: to.clone(), rename_fat: *rename_fat, count })
    }

    fn decode(&self, bytes: &[u8]) -> Option<Step> {
        let names = bytes.get(2 * ID_BYTES + 4..)?;
        let len =
            u32::from_le_bytes(bytes[2 * ID_BYTES..2 * ID_BYTES + 4].try_into().ok()?) as usize;
        let (name, from) = (names.get(..len)?, names.get(len..)?);
        // A name never leaves the folder the copy landed in, whatever the file says.
        if name.is_empty() || name == b".." || name == b"." || name.contains(&b'/') {
            return None;
        }
        let name = std::ffi::OsStr::from_bytes(name);
        let from = if from.is_empty() {
            self.base.join(name)
        } else {
            PathBuf::from(std::ffi::OsStr::from_bytes(from))
        };
        let mut step = copied_as(
            &from,
            &self.dest.join(name),
            identity(bytes)?,
            identity(&bytes[ID_BYTES..])?,
        );
        if self.rename_fat {
            crate::backend::fatnames::mark_step(&mut step);
        }
        Some(step)
    }

    fn step(&self, read: Option<Vec<u8>>) -> Result<Option<Step>, ListError> {
        read.map(|bytes| self.decode(&bytes).ok_or_else(|| ListError::damaged(&self.dest))).transpose()
    }

    pub(crate) fn next(&mut self) -> Result<Option<Step>, FleaError> {
        let read = self.reader.read_next(&mut self.at).map_err(|_| unread(&self.dest))?;
        self.step(read).map_err(|error| error.error)
    }

    // From the newest file back, for an undo; the first call starts at the end.
    pub(crate) fn previous(&mut self, remaining: usize) -> Result<Option<Step>, ListError> {
        let read = self.reader.read_previous(&mut self.at).map_err(|error| ListError::read(&self.dest, error))?;
        if read.is_some() != (remaining > 0) || read.is_some() && (self.at == self.first) != (remaining == 1) {
            return Err(ListError::damaged(&self.dest));
        }
        self.step(read)
    }

    // The synthetic step has two copies of the list identity. Keep the original in source and use
    // created to carry a bounded prefix. The original list remains usable until the journal is saved.
    pub(crate) fn remaining(&self, step: &Step, end: u64, gone: usize) -> Step {
        let mut rest = step.clone();
        if let Step::Copied { source, created, .. } = &mut rest {
            let (dev, ino, kind) = source.parts();
            *created = ItemIdentity::from_parts(dev, ino, kind, end, ((self.count.saturating_sub(gone)) as i64, 0), (0, 0), source.born());
        }
        rest
    }

    // Where the file that `previous` answers next ends.
    pub(crate) fn place(&self) -> u64 {
        self.at
    }

    pub(crate) fn backwards(mut self) -> List {
        self.at = self.end;
        self
    }
}

// Items a move, an undo or a redo gave a new identity: every list that names one is told, as the history's own steps are.
pub(crate) fn moved<'a>(pairs: impl IntoIterator<Item = (&'a ItemIdentity, &'a ItemIdentity)>) {
    let mut pairs = pairs.into_iter().peekable();
    if pairs.peek().is_none() {
        return;
    }
    let folders = guard(&FOLDERS).clone();
    let lists: Vec<_> = folders.iter().flat_map(|folder| lists_in(folder, false)).collect();
    if lists.is_empty() {
        return;
    }
    let map = RebaseMap::new(pairs);
    for manifest in lists.iter().filter_map(|(_, path)| open_list(path).ok()) {
        let (mut reader, mut at) = (manifest.records().reader(), 0);
        let _ = reader.next(&mut at);
        let mut body = at + WORD as u64;
        while let Ok(Some(bytes)) = reader.next(&mut at) {
            for from in [0, ID_BYTES] {
                let Some(was) = bytes.get(from..).and_then(identity) else {
                    continue;
                };
                let mut now = was.clone();
                map.moved(&mut now);
                if now != was {
                    let mut out = Vec::with_capacity(ID_BYTES);
                    put_identity(&mut out, &now);
                    let _ = manifest.file().write_all_at(&out, body + from as u64);
                }
            }
            body = at + WORD as u64;
        }
    }
}

#[cfg(kani)]
#[path = "undolistrecord_proofs.rs"]
mod proofs;
