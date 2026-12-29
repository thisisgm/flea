// Each serialized transfer appends its trees to one file and keeps a byte range per tree.
use super::{Coverage, Handle, MAX_BYTES, MAX_ENTRIES, Manifest, Records, Writer};
use crate::backend::undo::{Step, list};
use crate::backend::undocodec::{arr, n, parse_u64};
use crate::jsondoc::Json;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub(super) const MAX_BATCH_BYTES: u64 = 128 * 1024 * 1024;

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

    // Transfer history lives in the session directory. Copy the batch there once, before filing any of its slices.
    pub(crate) fn persist(&mut self, steps: &mut [Step]) {
        if cfg!(test) {
            return;
        }
        let Some(inner) = self.inner.take() else {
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
        let stored = list::store_manifest(|mut file| {
            if io::copy(&mut inner.file().take(inner.len()), &mut file)? != inner.len() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            file.sync_data()
        })
        .inspect_err(|error| eprintln!("flea: could not keep copy records: {error}"));
        for (handle, nonce) in trees {
            match &stored {
                Ok(id) => {
                    if let Some(records) = handle.records.take() {
                        handle.saved = Some(Saved {
                            nonce: Some(*id),
                            start: records.start(),
                            end: records.end(),
                        });
                        *nonce = Some(*id);
                    }
                }
                Err(_) => handle.saved = Some(Saved::default()),
            }
        }
    }
}

fn open_batch(src: &Path, dst: &Path) -> Option<Manifest> {
    use crate::backend::manifestdir::{candidate_dirs, current_uid, forbid_for, qualifying_dirs};
    let uid = current_uid();
    for dir in qualifying_dirs(&candidate_dirs(uid), &forbid_for(src, dst), uid) {
        if let Ok(manifest) = Manifest::new_on_filesystem(&dir) {
            return Some(manifest);
        }
    }
    eprintln!(
        "flea: no off-copy runtime directory for the manifest of {}",
        dst.display()
    );
    None
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Saved {
    nonce: Option<u64>,
    start: u64,
    end: u64,
}

impl Handle {
    pub(super) fn records(&self) -> Option<Records> {
        if let Some(records) = &self.records {
            return Some(records.clone());
        }
        let saved = self.saved.as_ref()?;
        let file = list::open_manifest(saved.nonce?)?;
        let len = file.metadata().ok()?.len();
        Manifest::over(file, len).range(saved.start, saved.end).ok()
    }

    pub(crate) fn saved_tree(&self) -> Option<Json> {
        let saved = self.saved.as_ref()?;
        Some(arr(vec![
            n(saved.start),
            n(saved.end),
            n(self.count),
            n(u8::from(self.complete())),
        ]))
    }

    pub(crate) fn from_tree(root: PathBuf, nonce: Option<u64>, tree: &Json) -> Self {
        let decode = || {
            let [start, end, count, complete] = tree.as_array()? else {
                return None;
            };
            let (start, end) = (parse_u64(start)?, parse_u64(end)?);
            let count = usize::try_from(parse_u64(count)?).ok()?;
            if end.checked_sub(start)? > MAX_BYTES || count == 0 || count > MAX_ENTRIES {
                return None;
            }
            let coverage = if parse_u64(complete)? == 1 {
                Coverage::Complete
            } else {
                Coverage::Partial
            };
            Some((Saved { nonce, start, end }, count, coverage))
        };
        match decode() {
            Some((saved, count, coverage)) => Self {
                records: None,
                saved: Some(saved),
                root,
                count,
                coverage,
            },
            None => Self::unrecorded(&root),
        }
    }
}
