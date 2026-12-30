// Tree-copy creation manifest in a private folder outside the copy, never in the journal entry.
use crate::backend::copyfile::proof::Proof;
use crate::backend::trashmanifest::{Manifest, Records};
use crate::error::{path_in_message, FleaError};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[path = "copymanifest_verify.rs"]
mod verify;
pub(crate) use verify::{check_owned, drive_type, own_times, times_hold, Tree, Verdict, UNKNOWN_DRIVE};

#[path = "copymanifest_store.rs"]
mod store;
pub(crate) use store::Batch;
#[cfg(test)]
pub(crate) use store::test_room;

// Twice the largest tree this product is benched against; past it the copy still runs, and Undo refuses it.
const MAX_ENTRIES: usize = 200_000;
// About 32 bytes of header plus short names times the entry cap, rounded up.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
#[path = "copymanifest_record.rs"]
mod record;
use record::{Decoded, HEADER, decode, encode_into};
#[cfg(test)]
use record::encode;
// The two length words Manifest::append writes around each record.
const FRAMING: u64 = 16;

// Buffered while the copy runs and appended every 64 KiB, so a 100,000-file tree never sits in memory whole.
pub struct Writer {
    inner: Arc<Mutex<Manifest>>,
    start: u64,
    end: u64,
    root: PathBuf,
    count: usize,
    overflow: bool,
    failed: Option<String>,
    buf: Vec<u8>,
    ends: Vec<u32>,
}

// Records reach the anonymous file in 64 KiB batches as the copy runs, so memory stays bounded whatever the tree holds.
const FLUSH_AT: usize = 65536;

// Without records it says only how many items a finished copy made.
// The journal step holds this instead of the records: an fd to the same anonymous file, so dropping the step closes the last holder and the manifest goes with it.
#[derive(Clone, Debug)]
pub struct Handle {
    records: Option<Records>,
    saved: Option<store::Saved>,
    root: PathBuf,
    count: usize,
    coverage: Coverage,
}

#[derive(Clone, Debug, PartialEq)]
enum Coverage {
    Partial,
    Complete,
}

// PartialEq is journal identity (which copy this belongs to), never proof that the filesystem still holds those paths; the per-record checks at undo time are that.
impl PartialEq for Handle {
    fn eq(&self, other: &Self) -> bool {
        self.root == other.root && self.count == other.count && self.saved == other.saved
    }
}

impl Handle {
    pub(crate) fn complete(&self) -> bool {
        self.coverage == Coverage::Complete
    }

    #[cfg(test)]
    pub(crate) fn test_complete(&mut self) {
        self.coverage = Coverage::Complete;
    }

    pub(crate) fn count(&self) -> usize {
        self.count
    }

    // A finished copy without records. Its count cannot authorize Undo.
    fn counted(root: &Path, count: usize) -> Self {
        Self { records: None, saved: None, root: root.to_path_buf(), count, coverage: Coverage::Complete }
    }

    pub(crate) fn requires_records(&self) -> bool {
        self.saved.is_some()
    }

    // A copy whose records are damaged, or open in another process: Undo refuses it rather than guess.
    fn unrecorded(root: &Path) -> Self {
        Self { records: None, saved: Some(store::Saved::default()), root: root.to_path_buf(), count: 0, coverage: Coverage::Partial }
    }

    // The records name items relative to the root, so a root spelled another way moves the whole manifest.
    pub(crate) fn respell(&mut self, respell: impl FnOnce(&mut PathBuf)) {
        respell(&mut self.root);
    }

    #[cfg(test)]
    pub fn fd_raw(&self) -> i32 {
        self.records.as_ref().unwrap().file_raw()
    }
}

pub struct Kept {
    pub path: PathBuf,
    pub reason: &'static str,
}

pub struct Report {
    pub total: usize,
    pub removed: usize,
    pub kept: Vec<Kept>,
    // No recovery record could be saved for the last item kept, which ended the removal there.
    pub unsaved: bool,
    pub(crate) retained: Option<crate::backend::undo::leafclaim::Retained>,
}

// Fallback means the stream never verified a record, so nothing is removed.
pub enum Outcome {
    Done(Report),
    Fallback,
}

// A tree copy records its destination; anything else keeps today's single check.
pub fn writer_for(src: &Path, dst: &Path) -> Option<Writer> {
    if !src.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    Batch::default().writer(src, dst)
}

// Past the caps, with no store, or with one that ran out of room, only the number of items is left for history.
// `entries` is how many items a copied folder at `root` holds, and none for anything else.
pub(crate) fn finish_complete(writer: Option<Writer>, root: &Path, entries: usize) -> Option<Handle> {
    let (handle, error) = finish_loud(writer);
    if let Some(error) = error {
        eprintln!("flea: {error}");
    }
    handle.map(|handle| Handle { coverage: Coverage::Complete, ..handle })
        .or_else(|| (entries > 0).then(|| Handle::counted(root, entries)))
}

// Finish a failed copy loud: Ok manifest or None, plus a loud error when the append itself failed.
pub fn finish_loud(writer: Option<Writer>) -> (Option<Handle>, Option<String>) {
    match writer {
        Some(writer) => match writer.finish() {
            Ok(manifest) => (manifest, None),
            Err(e) => (None, Some(e)),
        },
        None => (None, None),
    }
}

// Tests only: a handle whose stream verifies nothing, so remove_owned answers Fallback.
#[cfg(test)]
pub(crate) fn test_unverified(root: &std::path::Path) -> Handle {
    let mut inner = crate::backend::trashmanifest::Manifest::new_on_filesystem(root).expect("anonymous manifest");
    inner.append(b"framing without a record inside").expect("one damaged frame");
    Handle { records: Some(inner.records()), saved: None, root: root.to_path_buf(), count: 1, coverage: Coverage::Partial }
}

impl Writer {
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn relocate(&mut self, root: &Path) {
        self.root = root.to_path_buf();
    }

    // Tests record under their own sandbox, which names both ends; production names the real copy.
    #[cfg(test)]
    fn create(root: &Path) -> Result<Self, String> {
        Batch::default().writer(root, root).ok_or_else(|| "no copy manifest store".into())
    }

    // Identity arrives with the path from the caller's own descriptor (fstat, no lookup), so a rename between create and record cannot substitute another file.
    pub fn record(&mut self, named: &Path, meta: &std::fs::Metadata) {
        self.record_proved(named, meta, None);
    }

    pub(crate) fn record_proved(&mut self, named: &Path, meta: &std::fs::Metadata, proof: Option<Proof>) {
        if self.failed.is_some() || self.overflow || self.count >= store::max_entries() {
            self.overflow = true;
            return;
        }
        let rel = match named.strip_prefix(&self.root) {
            Ok(rel) => rel,
            Err(_) => {
                self.overflow = true;
                return;
            }
        };
        let rel = rel.as_os_str().as_bytes();
        // Encoded straight into the batch buffer, so a warm batch allocates nothing of its own.
        let need = HEADER + rel.len() + if proof.is_some() { 32 } else { 0 };
        // The buffer holds unframed records, so every buffered record's framing counts, not only the new one's.
        let framed = (self.ends.len() as u64 + 1) * FRAMING;
        let added = self.buf.len() as u64 + need as u64 + framed;
        if self.end - self.start + added > MAX_BYTES || self.end + added > store::MAX_BATCH_BYTES {
            self.overflow = true;
            return;
        }
        encode_into(&mut self.buf, meta, rel, proof);
        self.ends.push(self.buf.len() as u32);
        self.count += 1;
        if self.buf.len() >= FLUSH_AT {
            self.flush();
        }
    }

    // A stat this copy could not take records nothing: finish answers None and undo falls back to the whole-tree check.
    pub fn overflow(&mut self) {
        self.overflow = true;
    }

    #[cfg(test)]
    pub fn failed(&self) -> bool {
        self.failed.is_some()
    }

    // Every buffered record through Manifest in one write, so the framing lives in one place; a failed batch latches and finish reports it loud.
    fn flush(&mut self) {
        if self.failed.is_some() {
            self.buf.clear();
            self.ends.clear();
            return;
        }
        // Cleared rather than taken, so the next batch reuses both allocations.
        let mut start = 0usize;
        let mut records: Vec<&[u8]> = Vec::with_capacity(self.ends.len());
        for end in self.ends.iter().copied() {
            records.push(&self.buf[start..end as usize]);
            start = end as usize;
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match inner.append_all_labelled("copy manifest", &records) {
            Ok(()) => self.end = inner.len(),
            Err(e) => self.failed = Some(e),
        }
        self.buf.clear();
        self.ends.clear();
    }

    // Finish never stats the destination: every identity was captured at create, so a failed or cancelled copy answers at once.
    pub fn finish(mut self) -> Result<Option<Handle>, String> {
        if let Some(e) = self.failed {
            return Err(e);
        }
        if self.overflow || self.count == 0 {
            return Ok(None);
        }
        self.flush();
        if let Some(e) = self.failed.take() {
            return Err(e);
        }
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let records = inner.range(self.start, self.end)?;
        Ok(Some(Handle { records: Some(records), saved: None, root: self.root, count: self.count, coverage: Coverage::Partial }))
    }
}

#[path = "copymanifest_clear.rs"]
mod clear;
#[path = "copymanifest_remove.rs"]
mod remove;
#[cfg(test)]
pub use remove::remove_owned;
#[cfg(test)]
use remove::{contained, unfinished};
pub(crate) use remove::remove_owned_in;
pub(crate) use remove::remove_owned_at;

// Whole sentences for the existing undo reply shape: how many went, then the first kept item and why; the log names every kept item.
pub fn summarize(report: &Report) -> String {
    let (removed, total) = (report.removed, report.total);
    let Some(first) = report.kept.first() else {
        return if total == 1 {
            format!("Undo removed {removed} of 1 copied item.")
        } else {
            format!("Undo removed {removed} of {total} copied items.")
        };
    };
    for kept in &report.kept {
        eprintln!("flea: undo kept {}: {}", path_in_message(&kept.path), kept.reason);
    }
    let (path, reason) = (path_in_message(&first.path), first.reason);
    match (total == 1, report.kept.len()) {
        (true, 1) => format!("Undo removed {removed} of 1 copied item. {path} was kept: {reason}."),
        (false, 1) => format!("Undo removed {removed} of {total} copied items. {path} was kept: {reason}."),
        (true, many) => format!("Undo removed {removed} of 1 copied item. {many} were kept, first {path}: {reason}."),
        (false, many) => format!("Undo removed {removed} of {total} copied items. {many} were kept, first {path}: {reason}."),
    }
}

pub fn undo_err(to: &Path, msg: String) -> FleaError {
    FleaError { where_: "undo".into(), path: to.to_string_lossy().into(), msg }
}

#[cfg(test)]
#[path = "copymanifest_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "copymanifestcap_tests.rs"]
mod cap_tests;
