// The records of a folder that Undo copied back from another drive, for the older step that made the folder.
use super::store::Saved;
use super::{Handle, decode};
use crate::backend::undo::list;
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

// The names below a folder, each with its kind and length, and the date of a file.
type Items = HashMap<(PathBuf, u32, u64), (i64, i64)>;

// The coarsest date a drive in between keeps is two seconds, on FAT.
const COARSEST: i64 = 2;

impl Handle {
    // Whether `now` records the very items this did, copied to another drive and back. A drive can only cut a date off, and an edit
    // moves it on. A folder is told by its name, because its date moves with its items, and a link or a node by its length.
    pub(crate) fn same_items(&self, now: &Handle) -> bool {
        self.complete() && now.complete() && self.count == now.count && self.compared(now).unwrap_or(false)
    }

    fn compared(&self, now: &Handle) -> Option<bool> {
        let mut was = self.items()?;
        for (key, date) in now.items()? {
            let file = key.1 == libc::S_IFREG;
            let Some(before) = was.remove(&key) else { return Some(false) };
            if file && !(date <= before && before.0 - date.0 <= COARSEST) {
                return Some(false);
            }
        }
        Some(was.is_empty())
    }

    fn items(&self) -> Option<Items> {
        let records = self.records().ok()??;
        let (mut items, mut offset) = (Items::new(), records.start());
        while let Some(bytes) = records.next(&mut offset).ok()? {
            let record = decode(&bytes)?;
            let len = if record.kind == libc::S_IFDIR { 0 } else { record.len };
            items.insert((record.rel, record.kind, len), record.mtime);
        }
        Some(items)
    }

    // These records under the name another step knows the folder by.
    pub(crate) fn for_root_of(&self, step: &Handle) -> Handle {
        Handle { root: step.root.clone(), ..self.clone() }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    // Files the records beside the history, so that every window finds them. None leaves the older step as it is.
    pub(crate) fn saved_in(&self, history: &Path) -> Option<(Handle, u64)> {
        let records = self.records.as_ref()?;
        let nonce = list::store_manifest(history, |mut file| {
            let mut offset = records.start();
            let mut out = io::BufWriter::new(&mut file);
            while let Some(bytes) = records.next(&mut offset).map_err(io::Error::other)? {
                let length = (bytes.len() as u64).to_le_bytes();
                for part in [&length[..], &bytes, &length] {
                    out.write_all(part)?;
                }
            }
            out.flush()?;
            drop(out);
            file.sync_data()
        })
        .inspect_err(|error| eprintln!("flea: could not keep copy records: {error}"))
        .ok()?;
        let saved = Saved { nonce: Some(nonce), start: 0, end: records.end() - records.start() };
        Some((Handle { records: None, saved: Some(saved), ..self.clone() }, nonce))
    }
}
