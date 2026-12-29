// Claim the exact reviewed payload and metadata before deletion; later arrivals keep their original names.
mod cancel;
mod claims;
pub use claims::{restore_many, RESTORE_BATCH_ITEMS};
mod file_claim;
use file_claim::{reviewed_directory, InodeMarks};
mod gvfs_claim;
mod held;
use held::{identity_at, remove_at};
mod lend;
mod node;
mod parents;
mod path;
mod recovery;
mod rename;
use rename::{claim_rename_raw, rename, rename_claim};
use cancel::{match_tree, matches, remove_tree};
#[cfg(test)]
use cancel::{match_walks, remove_tree_cancellable};
use flea::bytename::ExactText as _;
use parents::{optional_dir_at, parent_at};
pub use path::{delete_paths_many, PathReview};
#[cfg(test)]
mod cancel_tests;
use recovery::Recovery;
pub use recovery::{recover, recovery_root, FolderSyncs, RecoveryReport};

use crate::backend::trashmanifest::{
    Batch, Cancellation, Manifest, Op, Outcome, Records, Refusal, Refuse,
};
use crate::json::{escape, field_str, field_usize};
use crate::oflags::O_NOFOLLOW;
use std::collections::BTreeMap;
use std::ffi::{CString, OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(target_arch = "x86_64")]
const O_DIRECTORY: i32 = 0o200000;
#[cfg(target_arch = "aarch64")]
const O_DIRECTORY: i32 = 0o40000;
const FILE_TYPE: u32 = 0o170000;
const DIRECTORY_TYPE: u32 = 0o040000;
static NEXT: AtomicUsize = AtomicUsize::new(1);
#[cfg(test)]
pub(crate) fn take_record_barriers() -> usize {
    recovery::ITEM_BARRIERS.with(|count| count.replace(0))
}

#[derive(Clone, Debug, PartialEq)]
struct Identity {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: i64,
    nanos: i64,
    mode: u32,
}
impl Identity {
    fn directory(&self) -> bool {
        self.mode & FILE_TYPE == DIRECTORY_TYPE
    }
    fn saved(&self) -> String {
        format!(
            "{},{},{},{},{},{}",
            self.dev, self.ino, self.size, self.mtime, self.nanos, self.mode
        )
    }
    // Sample identity: "2049,123,8,1788861600,0,33188".
    fn from_saved(text: &str) -> Result<Self, Refusal> {
        let parts: Vec<_> = text.split(',').collect();
        if parts.len() != 6 {
            return Err(Refusal::changed("Invalid Trash review identity."));
        }
        Ok(Self {
            dev: parts[0].parse().ok().changed("Invalid Trash device.")?,
            ino: parts[1].parse().ok().changed("Invalid Trash inode.")?,
            size: parts[2].parse().ok().changed("Invalid Trash size.")?,
            mtime: parts[3].parse().ok().changed("Invalid Trash mtime.")?,
            nanos: parts[4]
                .parse()
                .ok()
                .changed("Invalid Trash nanoseconds.")?,
            mode: parts[5].parse().ok().changed("Invalid Trash mode.")?,
        })
    }
    fn of(meta: &Metadata) -> Self {
        let value = Self {
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.len(),
            mtime: meta.mtime(),
            nanos: meta.mtime_nsec(),
            mode: meta.mode(),
        }
        .read();
        #[cfg(test)]
        let value = fuse_trash_tests::directory_stat(value);
        value
    }
    fn matches_survivor(&self, current: &Self) -> bool {
        if self.mode & 0o170000 == 0o040000 {
            // Removing reviewed children changes directory size and mtime, but never its inode or mode.
            self.dev == current.dev && self.ino == current.ino && self.mode == current.mode
        } else {
            self == current
        }
    }
}
struct Node {
    relative: PathBuf,
    identity: Identity,
    children: u64,
}
#[derive(Clone, Debug)]
pub struct Reviewed {
    path: PathBuf,
    info: PathBuf,
    payload: Identity,
    metadata: Identity,
    tree: Option<Records>,
    nodes: usize,
    bytes: u64,
}

fn open_dir(path: &Path) -> Result<File, Refusal> {
    OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_DIRECTORY)
        .open(path)
        .map_err(|e| {
            Refusal::os(
                Outcome::Changed,
                &format!("Could not open Trash folder {}", path.display()),
                &e,
            )
        })
}
fn fd_path(file: &File, name: &OsStr) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd())).join(name)
}
fn identity(path: &Path) -> std::io::Result<Identity> {
    let result = path.symlink_metadata().map(|m| Identity::of(&m));
    #[cfg(test)]
    let result = claim_tests::renumber_staged(path, result);
    #[cfg(test)]
    let result = directory_tests::renumber_staged(path, result);
    result
}
fn snapshot_tree(
    path: &Path,
    payload: &Identity,
    manifest: &mut Manifest,
    scratch: &Path,
    cancel: &Cancellation,
) -> Result<(Records, u64, usize), Refusal> {
    Reviewed::snapshot_tree(path, payload, manifest, scratch, cancel)
}

// Sample .trashinfo: "[Trash Info]\nPath=/original/photo%20one.jpg\nDeletionDate=2026-09-08T10:00:00\n".
// Every refusal here is a damaged record, since a metadata file that parses badly was never the user's change.
pub(crate) fn original_path(metadata: &File, trash_root: &Path) -> Result<PathBuf, Refusal> {
    // Linux absolute paths passed to the restore syscall cannot exceed PATH_MAX bytes.
    const PATH_MAX: u64 = 4096;
    const MAX_ENCODED_PATH: u64 = PATH_MAX * 3;
    const PATH_PREFIX_BYTES: u64 = 5;
    let mut reader = BufReader::new(metadata);
    let mut section = false;
    let mut original = None;
    loop {
        let mut line = String::new();
        let bytes = reader
            .by_ref()
            .take(MAX_ENCODED_PATH + PATH_PREFIX_BYTES + 1)
            .read_line(&mut line)
            .refuse(Outcome::Damaged, "Could not parse Trash metadata")?;
        if bytes == 0 {
            break;
        }
        if !line.ends_with('\n') && bytes as u64 == MAX_ENCODED_PATH + PATH_PREFIX_BYTES + 1 {
            return Err(Refusal::new(
                Outcome::Damaged,
                "Trash metadata contains a line longer than the supported filesystem path.",
            ));
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.starts_with('[') {
            section = line == "[Trash Info]";
            continue;
        }
        if !section {
            continue;
        }
        if let Some(value) = line.strip_prefix("Path=") {
            if original.is_some() {
                return Err(Refusal::new(
                    Outcome::Damaged,
                    "Trash metadata contains duplicate original paths.",
                ));
            }
            let decoded = PathBuf::from(OsString::from_vec(crate::paths::percent_decode_bytes(
                value,
            )));
            if decoded.as_os_str().is_empty()
                || decoded
                    .components()
                    .any(|part| matches!(part, std::path::Component::ParentDir))
            {
                return Err(Refusal::new(
                    Outcome::Damaged,
                    "Trash metadata contains an invalid original path.",
                ));
            }
            let path = if decoded.is_absolute() {
                decoded
            } else {
                let volume = if trash_root
                    .file_name()
                    .and_then(OsStr::to_str)
                    .map(|name| name.starts_with(".Trash-"))
                    .unwrap_or(false)
                {
                    trash_root.parent()
                } else if trash_root.parent().and_then(Path::file_name)
                    == Some(OsStr::new(".Trash"))
                {
                    trash_root.parent().and_then(Path::parent)
                } else {
                    None
                }
                .refuse(
                    Outcome::Damaged,
                    "Relative Trash original path has no supported volume root.",
                )?;
                volume.join(decoded)
            };
            if path.file_name().is_none() {
                return Err(Refusal::new(
                    Outcome::Damaged,
                    "Trash original path names a filesystem root.",
                ));
            }
            original = Some(path);
        }
    }
    original.refuse(Outcome::Damaged, "Trash metadata has no original path.")
}

// Completed steps distinguish a record still held from a removal whose durability could not be confirmed.
fn finish(journal: Recovery, op: Op, done: bool) -> Result<(), Refusal> {
    journal
        .complete_with(done.then_some(op))
        .map_err(|refusal| {
            let effect = done.then_some(op);
            let outcome = match refusal.outcome() {
                Outcome::RecordUnconfirmed(_) => Outcome::RecordUnconfirmed(effect),
                _ => Outcome::RecordLeft(effect),
            };
            refusal.wrap(outcome)
        })
}
// After rollback the original refusal stands; only the record cleanup failure is logged here.
fn settle(journal: Recovery, op: Op) {
    if let Err(left) = finish(journal, op, false) {
        left.logged();
    }
}

impl Reviewed {
    pub fn inspect(path: PathBuf, gio_identity: &str) -> Result<Self, Refusal> {
        if !path.is_absolute()
            || path
                .parent()
                .and_then(Path::file_name)
                .and_then(|s| s.to_str())
                != Some("files")
        {
            return Err(Refusal::changed(
                "Trash provider did not supply a supported backing path.",
            ));
        }
        let name = path.file_name().changed("Trash filename is missing.")?;
        let root = path
            .parent()
            .and_then(Path::parent)
            .changed("Trash root is missing.")?;
        let info = root
            .join("info")
            .join(crate::backend::hometrash::info_name(name));
        let payload = identity(&path).changed("Trash item unreadable")?;
        if gio_identity != format!("l{}:{}", payload.dev, payload.ino) {
            return Err(Refusal::changed("Trash identity changed while reading it."));
        }
        let info_meta = info
            .symlink_metadata()
            .changed("Trash metadata unreadable")?;
        if !info_meta.is_file() {
            return Err(Refusal::changed("Trash metadata is not a regular file."));
        }
        Ok(Self {
            path,
            info,
            payload,
            metadata: Identity::of(&info_meta),
            tree: None,
            nodes: 0,
            bytes: 0,
        })
    }
    pub fn bytes(&self, deadline: std::time::Instant) -> crate::backend::dirsize::DirSize {
        if !self.unchanged() {
            return crate::backend::dirsize::DirSize {
                bytes: 0,
                partial: true,
            };
        }
        let mut result = match self.path.symlink_metadata() {
            Ok(meta) if meta.is_dir() => crate::backend::dirsize::walk_until(&self.path, deadline),
            Ok(meta) => crate::backend::dirsize::DirSize {
                bytes: meta.len(),
                partial: false,
            },
            Err(_) => crate::backend::dirsize::DirSize {
                bytes: 0,
                partial: true,
            },
        };
        result.partial |= !self.unchanged();
        result
    }
    pub fn selection_identity(&self) -> String {
        // This ephemeral value is compared within one backend session, never parsed or persisted.
        format!("{:?}|{:?}", self.payload, self.metadata)
    }
    pub fn thumbnail(&self) -> Option<(PathBuf, i64)> {
        (self.thumbnail_path().is_some() && self.unchanged())
            .then(|| (self.path.clone(), self.payload.mtime))
    }
    pub fn thumbnail_path(&self) -> Option<&Path> {
        (self.payload.mode & 0o170000 == 0o100000).then_some(&self.path)
    }
    pub fn provider_identity(&self) -> String {
        format!("l{}:{}", self.payload.dev, self.payload.ino)
    }
    pub fn same_item(&self, other: &Self) -> bool {
        self.path == other.path
            && self.info == other.info
            && self.payload.dev == other.payload.dev
            && self.payload.ino == other.payload.ino
            && self.payload.mode & 0o170000 == other.payload.mode & 0o170000
            && self.metadata.dev == other.metadata.dev
            && self.metadata.ino == other.metadata.ino
    }
    // Cleanup failures after payload removal still retire this item's thumbnail namespace.
    pub fn departed_uri(&self, result: &Result<(), Refusal>) -> Option<String> {
        let completed = match result {
            Ok(()) => true,
            Err(refusal) => matches!(
                refusal.outcome(),
                Outcome::InfoLeft(_, _)
                    | Outcome::FolderLeft(_, _)
                    | Outcome::RecordLeft(Some(_))
                    | Outcome::RecordUnconfirmed(Some(_))
            ),
        };
        completed.then(|| super::thumbcache::uri_for(&self.path))
    }
}

#[cfg(test)]
#[path = "trashdelete/refusal_tests.rs"]
mod refusal_tests;

// Compatibility deletion hooks used by trashdelete::tests.
#[cfg(test)]
#[path = "trashdelete/deletetest.rs"]
mod deletetest;

#[cfg(test)]
#[path = "trashdelete/tests.rs"]
mod tests;

#[cfg(test)]
mod claim_tests;

#[cfg(test)]
mod directory_tests;

#[cfg(test)]
mod fuse_trash_tests;

#[cfg(kani)]
#[path = "trashdelete_proofs.rs"]
mod proofs;
