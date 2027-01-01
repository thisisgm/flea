// How a list of copied files is written, read back and told of a move, one framed record a file.
use super::{hold, make_folder, meet, step_of, ListHold};
use crate::backend::manifestdir::current_uid;
use crate::backend::opsreq::destdir::spelled;
use crate::backend::trashmanifest::{Manifest, Reader};
use crate::backend::undo::{copied_as, nonce_high_once, ItemIdentity, Step};
use crate::error::FleaError;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

#[path = "undolistrebase.rs"]
mod rebase;
#[cfg(test)]
pub(crate) use rebase::moved_split;
pub(crate) use rebase::{
    moved, moved_except, open_lists_dir, rebase_list_step, scan_known_lists, scan_known_lists_in,
    scan_list_at, scan_list_for_capture,
};

#[path = "undolistwire.rs"]
mod wire;
use wire::{decode_name, decode_paths, identity, put_identity, word, MAGIC, WORD};
pub(super) use wire::{COUNT_AT, FRAMING, ID_BYTES};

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
        let permanent = matches!(
            error.kind(),
            ErrorKind::NotFound
                | ErrorKind::InvalidData
                | ErrorKind::UnexpectedEof
                | ErrorKind::NotADirectory
                | ErrorKind::IsADirectory
        ) || error.raw_os_error() == Some(libc::ELOOP);
        Self {
            error: unread(dest),
            transient: !permanent,
        }
    }

    fn damaged(dest: &Path) -> Self {
        Self {
            error: unread(dest),
            transient: false,
        }
    }
}

// The user owns the list and a move can rewrite identities in it without changing its length.
fn open_list(path: &Path) -> io::Result<Manifest> {
    #[cfg(test)]
    crate::backend::undoprobe::list_lstat(crate::backend::undoshare::lock_is_held());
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
        let Step::Copied {
            from,
            to,
            source,
            created,
            rename_fat,
            ..
        } = step
        else {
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
        if ItemIdentity::record(&meta).parts() != source.parts()
            || source.to_parts().3 != manifest.len()
        {
            return Err(damaged());
        }
        let (mut reader, mut first) = (manifest.records().reader(), 0);
        let head = reader
            .read_next(&mut first)
            .map_err(read)?
            .filter(|head| head.starts_with(MAGIC))
            .ok_or_else(damaged)?;
        let full_count = word(&head, 1)
            .and_then(|word| usize::try_from(word).ok())
            .ok_or_else(damaged)?;
        let (end, count) = if created == source {
            (manifest.len(), full_count)
        } else {
            let (_, _, _, end, (count, nanos), changed, _) = created.to_parts();
            let count = usize::try_from(count).map_err(|_| damaged())?;
            if !source.same_item(created)
                || changed != (0, 0)
                || nanos != 0
                || end <= first
                || end >= manifest.len()
                || count == 0
                || count >= full_count
            {
                return Err(damaged());
            }
            (end, count)
        };
        let reader = manifest.range(first, end).map_err(|_| damaged())?.reader();
        let base = PathBuf::from(std::ffi::OsStr::from_bytes(&head[2 * WORD..]));
        Ok(Self {
            reader,
            first,
            at: first,
            end,
            base,
            dest: to.clone(),
            rename_fat: *rename_fat,
            count,
        })
    }

    fn decode(&self, bytes: &[u8]) -> Option<Step> {
        let (name, from) = decode_paths(&self.base, bytes)?;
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
        read.map(|bytes| {
            self.decode(&bytes)
                .ok_or_else(|| ListError::damaged(&self.dest))
        })
        .transpose()
    }

    pub(crate) fn next(&mut self) -> Result<Option<Step>, FleaError> {
        let read = self
            .reader
            .read_next(&mut self.at)
            .map_err(|_| unread(&self.dest))?;
        self.step(read).map_err(|error| error.error)
    }

    // From the newest file back, for an undo; the first call starts at the end.
    pub(crate) fn previous(&mut self, remaining: usize) -> Result<Option<Step>, ListError> {
        let read = self
            .reader
            .read_previous(&mut self.at)
            .map_err(|error| ListError::read(&self.dest, error))?;
        if read.is_some() != (remaining > 0)
            || read.is_some() && (self.at == self.first) != (remaining == 1)
        {
            return Err(ListError::damaged(&self.dest));
        }
        self.step(read)
    }

    // The synthetic step has two copies of the list identity. Keep the original in source and use
    // created to carry a bounded prefix. The original list remains usable until the journal is saved.
    pub(crate) fn remaining(&self, step: &Step, end: u64, gone: usize) -> Step {
        let mut rest = step.clone();
        if let Step::Copied {
            source, created, ..
        } = &mut rest
        {
            let (dev, ino, kind) = source.parts();
            *created = ItemIdentity::from_parts(
                dev,
                ino,
                kind,
                end,
                ((self.count.saturating_sub(gone)) as i64, 0),
                (0, 0),
                source.born(),
            );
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

#[cfg(kani)]
#[path = "undolistrecord_proofs.rs"]
mod proofs;
