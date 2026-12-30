// Each serialized transfer appends its trees to one file and keeps a byte range per tree.
use super::{Coverage, Handle, MAX_BYTES, MAX_ENTRIES, Manifest, Records, Writer};
use crate::backend::undo::{Step, list};
use crate::backend::undocodec::{arr, n, parse_u64};
use crate::jsondoc::Json;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub(super) const MAX_BATCH_BYTES: u64 = 128 * 1024 * 1024;

#[cfg(not(test))]
pub(super) fn max_entries() -> usize {
    MAX_ENTRIES
}

#[cfg(test)]
pub(super) fn max_entries() -> usize {
    ROOM.get().unwrap_or(MAX_ENTRIES)
}

#[cfg(test)]
thread_local! {
    static ROOM: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

// Sample input: Some(2) ends every manifest of this thread after two entries, Some(0) leaves no store, None restores both.
#[cfg(test)]
pub(crate) fn test_room(entries: Option<usize>) {
    ROOM.set(entries);
}

#[derive(Default)]
pub(crate) struct Batch {
    inner: Option<Arc<Mutex<Manifest>>>,
}

impl Batch {
    pub(crate) fn writer(&mut self, src: &Path, root: &Path) -> Option<Writer> {
        if !root.is_absolute() {
            return None;
        }
        let inner = match &self.inner {
            Some(inner) => inner,
            None => self
                .inner
                .insert(Arc::new(Mutex::new(open_batch(src, root)?))),
        };
        let start = inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len();
        Some(Writer {
            inner: inner.clone(),
            root: root.to_path_buf(),
            start,
            end: start,
            count: 0,
            overflow: false,
            failed: None,
            buf: Vec::new(),
            ends: Vec::new(),
        })
    }

    // Copy the batch once into the folder the history lives in, before filing any of its slices.
    pub(crate) fn persist(&mut self, history: Option<&Path>, steps: &mut [Step]) {
        let (Some(inner), Some(history)) = (self.inner.take(), history) else {
            return;
        };
        let inner = inner.lock().unwrap_or_else(|error| error.into_inner());
        let mut trees = steps
            .iter_mut()
            .filter_map(|step| match step {
                Step::Copied {
                    manifest: Some(handle),
                    manifest_nonce,
                    ..
                } if handle
                    .records
                    .as_ref()
                    .is_some_and(|records| records.on(&inner)) =>
                {
                    Some((handle, manifest_nonce))
                }
                _ => None,
            })
            .peekable();
        if trees.peek().is_none() {
            return;
        }
        let stored = list::store_manifest(history, |mut file| {
            if io::copy(&mut inner.file().take(inner.len()), &mut file)? != inner.len() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            file.sync_data()
        })
        .inspect_err(|error| eprintln!("flea: could not keep copy records: {error}"));
        // Unsaved records stay open in this process. Another window cannot use them.
        let Ok(id) = stored else { return };
        for (handle, nonce) in trees {
            if let Some(records) = handle.records.take() {
                handle.saved = Some(Saved {
                    nonce: Some(id),
                    start: records.start(),
                    end: records.end(),
                });
                *nonce = Some(id);
            }
        }
    }
}

fn open_batch(src: &Path, dst: &Path) -> Option<Manifest> {
    use crate::backend::manifestdir::{current_uid, record_dirs, stores};
    #[cfg(test)]
    if ROOM.get() == Some(0) {
        return None;
    }
    let uid = current_uid();
    let opened = stores(&record_dirs(uid), src, dst, uid)
        .find_map(|dir| Manifest::new_on_filesystem(&dir).ok());
    if opened.is_none() {
        eprintln!("flea: no private folder for the records of {}", dst.display());
    }
    opened
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Saved {
    pub(super) nonce: Option<u64>,
    pub(super) start: u64,
    pub(super) end: u64,
}

impl Handle {
    pub(crate) fn has_records(&self) -> bool {
        self.records.is_some() || self.records().is_ok_and(|records| records.is_some())
    }

    // What the shared history keeps for records that only this process has open. Without the records of a copy that stopped
    // partway nothing tells its items from another program's, so the entry says that they are needed. A finished one has its count.
    pub(crate) fn elsewhere(&self) -> Self {
        if self.complete() { Self::counted(&self.root, self.count) } else { Self::unrecorded(&self.root) }
    }

    // None is a saved file the size cap took away, or a copy that never had records; an error is one that is there and cannot be used.
    pub(super) fn records(&self) -> io::Result<Option<Records>> {
        if let Some(records) = &self.records {
            return Ok(Some(records.clone()));
        }
        let damaged = || io::Error::from(io::ErrorKind::InvalidData);
        let Some(saved) = &self.saved else { return Ok(None) };
        let Some(file) = list::open_manifest(saved.nonce.ok_or_else(damaged)?)? else {
            return Ok(None);
        };
        let len = file.metadata()?.len();
        Manifest::over(file, len)
            .range(saved.start, saved.end)
            .map(Some)
            .map_err(io::Error::other)
    }

    // Sample output: [0,90,1,1] is one item, recorded in these bytes. [0,0,9,1] is a finished copy of nine items without records.
    pub(crate) fn saved_tree(&self) -> Json {
        let kept = if self.saved.is_none() { self.elsewhere() } else { self.clone() };
        let saved = kept.saved.clone().unwrap_or_default();
        arr(vec![n(saved.start), n(saved.end), n(kept.count), n(u8::from(kept.complete()))])
    }

    pub(crate) fn from_tree(root: PathBuf, nonce: Option<u64>, tree: &Json) -> Self {
        let decode = || {
            let [start, end, count, complete] = tree.as_array()? else {
                return None;
            };
            let (start, end) = (parse_u64(start)?, parse_u64(end)?);
            let count = usize::try_from(parse_u64(count)?).ok()?;
            if (start, end) == (0, 0) && count > 0 && parse_u64(complete)? == 1 {
                return Some((None, count, Coverage::Complete));
            }
            let bytes = end.checked_sub(start)?;
            if bytes == 0 || bytes > MAX_BYTES || count == 0 || count > MAX_ENTRIES {
                return None;
            }
            let coverage = if parse_u64(complete)? == 1 {
                Coverage::Complete
            } else {
                Coverage::Partial
            };
            Some((Some(Saved { nonce, start, end }), count, coverage))
        };
        match decode() {
            Some((saved, count, coverage)) => Self {
                records: None,
                saved,
                root,
                count,
                coverage,
            },
            None => Self::unrecorded(&root),
        }
    }
}
