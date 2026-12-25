// Claim the exact reviewed payload and metadata before deletion; later arrivals keep their original names.
mod cancel;
mod claims;
pub use claims::{restore_many, RESTORE_BATCH_ITEMS};
mod file_claim;
mod held;
use held::{identity_at, remove_at};
mod lend;
mod node;
mod parents;
mod path;
mod recovery;
use cancel::remove_tree_cancellable;
use flea::bytename::ExactText as _;
use parents::{optional_dir_at, parent_at};
pub use path::PathReview;
#[cfg(test)]
mod cancel_tests;
use recovery::Recovery;
pub use recovery::{recover, recovery_root, FolderSyncs, RecoveryReport};

use crate::backend::trashmanifest::{
    Batch, Cancellation, Manifest, Op, Outcome, Records, Refusal, Refuse,
};
use crate::json::{escape, field_str, field_usize};
use crate::oflags::O_NOFOLLOW;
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
const RENAME_NOREPLACE: u32 = 1;
// A kernel without renameat2 flags answers EINVAL, an old FUSE daemon EOPNOTSUPP.
const EINVAL: i32 = 22;
const EOPNOTSUPP: i32 = 95;
const FILE_TYPE: u32 = 0o170000;
const DIRECTORY_TYPE: u32 = 0o040000;
static NEXT: AtomicUsize = AtomicUsize::new(1);
#[cfg(test)]
thread_local! {
    static MATCH_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
#[cfg(test)]
fn match_walks() -> usize {
    MATCH_WALKS.with(|walks| walks.get())
}
#[cfg(test)]
pub(crate) fn take_record_barriers() -> usize {
    recovery::ITEM_BARRIERS.with(|count| count.replace(0))
}
unsafe extern "C" {
    fn renameat2(
        oldfd: i32,
        old: *const std::os::raw::c_char,
        newfd: i32,
        new: *const std::os::raw::c_char,
        flags: u32,
    ) -> i32;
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
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.len(),
            mtime: meta.mtime(),
            nanos: meta.mtime_nsec(),
            mode: meta.mode(),
        }
        .read()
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

fn matches(
    tree: &Records,
    base: &File,
    root: &OsStr,
    cancel: &Cancellation,
) -> Result<bool, Refusal> {
    #[cfg(test)]
    MATCH_WALKS.with(|walks| walks.set(walks.get() + 1));
    let (mut reader, mut offset) = (tree.reader(), tree.start());
    while let Some(bytes) = reader
        .next(&mut offset)
        .changed("Trash review unreadable")?
    {
        cancel.check().map_err(Refusal::cancelled)?;
        let node = Node::decode(&bytes)?;
        let Ok((parent, name)) = parent_at(base, root, &node.relative) else {
            return Ok(false);
        };
        if identity_at(&parent, &name).ok().as_ref() != Some(&node.identity) {
            return Ok(false);
        }
        if node.directory() {
            let directory = open_dir(&fd_path(&parent, &name))?;
            let mut children = 0;
            for entry in std::fs::read_dir(fd_path(&directory, OsStr::new(".")))
                .changed("Could not read a Trash folder")?
            {
                cancel.check().map_err(Refusal::cancelled)?;
                entry.changed("Could not read a Trash folder entry")?;
                children += 1;
            }
            if children != node.children
                || identity_at(&parent, &name).ok().as_ref() != Some(&node.identity)
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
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
// The error is io_message's plain clause, so each caller can say it under the outcome of its own step.
fn rename(from: &File, old: &OsStr, to: &File, new: &OsStr) -> Result<(), String> {
    #[cfg(test)]
    directory_tests::renamed();
    rename_claim(from, old, to, new).map_err(|(_, reason)| reason)
}
fn rename_claim(
    from: &File,
    old: &OsStr,
    to: &File,
    new: &OsStr,
) -> Result<(), (ErrorKind, String)> {
    let old = CString::new(old.as_bytes())
        .map_err(|_| (ErrorKind::InvalidInput, "Invalid Trash filename.".into()))?;
    let new = CString::new(new.as_bytes()).map_err(|_| {
        (
            ErrorKind::InvalidInput,
            "Invalid quarantine filename.".into(),
        )
    })?;
    if unsafe {
        renameat2(
            from.as_raw_fd(),
            old.as_ptr(),
            to.as_raw_fd(),
            new.as_ptr(),
            RENAME_NOREPLACE,
        )
    } != 0
    {
        let error = std::io::Error::last_os_error();
        // A kernel without the flag answers EINVAL or EOPNOTSUPP, so the path fallback moves it.
        return match error.raw_os_error() {
            Some(EINVAL) | Some(EOPNOTSUPP) => rename_by_path(from, &old, to, &new)
                .map_err(|e| (e.kind(), crate::error::io_message(&e))),
            _ => Err((error.kind(), crate::error::io_message(&error))),
        };
    }
    Ok(())
}

// The fd rename above names no path, so the fallback resolves both ends through this process's own descriptor table.
fn rename_by_path(from: &File, old: &CString, to: &File, new: &CString) -> std::io::Result<()> {
    let from_path = PathBuf::from(format!("/proc/self/fd/{}", from.as_raw_fd()))
        .join(OsStr::from_bytes(old.as_bytes()));
    let to_path = PathBuf::from(format!("/proc/self/fd/{}", to.as_raw_fd()))
        .join(OsStr::from_bytes(new.as_bytes()));
    crate::backend::renamecompat::rename_noreplace(&from_path, &to_path)
}
fn identity(path: &Path) -> std::io::Result<Identity> {
    let result = path.symlink_metadata().map(|m| Identity::of(&m));
    #[cfg(test)]
    let result = claim_tests::renumber_staged(path, result);
    #[cfg(test)]
    let result = directory_tests::renumber_staged(path, result);
    result
}
// A review that cannot be stored refuses the deletion before it starts, whatever the disk said.
fn stored<T>(result: Result<T, String>, what: &str) -> Result<T, Refusal> {
    result
        .refuse(Outcome::Prepare(Op::Delete), what)
        .map_err(|refusal| refusal.because("the review could not be saved"))
}

fn check_directory_identity(directory: &File, expected: &Identity) -> Result<(), Refusal> {
    if Identity::of(
        &directory
            .metadata()
            .changed("Trash folder unreadable while reviewing")?,
    ) != *expected
    {
        return Err(Refusal::changed(
            "Trash directory changed while reviewing it.",
        ));
    }
    Ok(())
}

fn snapshot_tree(
    path: &Path,
    payload: &Identity,
    manifest: &mut Manifest,
    scratch: &Path,
    cancel: &Cancellation,
) -> Result<(Records, u64, usize), Refusal> {
    let files = open_dir(path.parent().changed("Missing Trash parent.")?)?;
    let name = path.file_name().changed("Missing Trash filename.")?;
    let mut queue = stored(Manifest::new(scratch), "Could not start the Trash review")?;
    stored(
        queue.append(
            &Node {
                relative: PathBuf::new(),
                identity: payload.clone(),
                children: 0,
            }
            .encode(),
        ),
        "Could not write the Trash review",
    )?;
    let start = manifest.len();
    let (mut reviewed, mut queued) = (Batch::default(), Batch::default());
    let (mut waiting, mut cursor) = (queue.records().reader(), 0);
    let mut bytes = 0u64;
    let mut nodes = 0usize;
    while let Some(record) = stored(waiting.next(&mut cursor), "Could not read the Trash review")? {
        cancel.check().map_err(Refusal::said)?;
        let mut node = Node::decode(&record)?;
        let (parent, entry_name) = parent_at(&files, name, &node.relative)?;
        if identity_at(&parent, &entry_name).changed("Trash item unreadable while reviewing")?
            != node.identity
        {
            return Err(Refusal::changed(
                "Trash changed while reviewing its contents.",
            ));
        }
        if node.directory() {
            let directory = open_dir(&fd_path(&parent, &entry_name))?;
            check_directory_identity(&directory, &node.identity)?;
            for entry in std::fs::read_dir(fd_path(&directory, OsStr::new(".")))
                .changed("Could not read a Trash folder")?
            {
                cancel.check().map_err(Refusal::said)?;
                let child_name = entry
                    .changed("Could not read a Trash folder entry")?
                    .file_name();
                let child = Node {
                    relative: node.relative.join(&child_name),
                    identity: identity_at(&directory, &child_name)
                        .changed("Trash item unreadable while reviewing")?,
                    children: 0,
                };
                stored(
                    queued.push(&mut queue, child.encode()),
                    "Could not write the Trash review",
                )?;
                node.children += 1;
            }
            // The walk may reach these next, so the queue holds every child before the folder is done.
            stored(queued.flush(&mut queue), "Could not write the Trash review")?;
            waiting.grow(&queue);
            check_directory_identity(&directory, &node.identity)?;
        } else {
            bytes = bytes
                .checked_add(node.identity.size)
                .changed("Trash byte total exceeds the supported range.")?;
        }
        stored(
            reviewed.push(manifest, node.encode()),
            "Could not write the Trash review",
        )?;
        nodes = nodes
            .checked_add(1)
            .changed("Trash file total exceeds the supported range.")?;
    }
    stored(reviewed.flush(manifest), "Could not write the Trash review")?;
    let tree = stored(
        manifest.range(start, manifest.len()),
        "Could not read the Trash review",
    )?;
    if identity(path).ok().as_ref() != Some(payload) || !matches(&tree, &files, name, cancel)? {
        return Err(Refusal::changed(
            "Trash changed while reviewing its contents.",
        ));
    }
    Ok((tree, bytes, nodes))
}
fn remove_tree(tree: &Records, quarantine: &File, refused: Refusal) -> Result<(), Refusal> {
    remove_tree_cancellable(
        tree,
        quarantine,
        refused,
        &Cancellation::default(),
        &mut || {},
    )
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
    pub fn snapshot(
        &mut self,
        manifest: &mut Manifest,
        scratch: &Path,
        cancel: &Cancellation,
    ) -> Result<u64, Refusal> {
        self.tree = None;
        let (tree, bytes, nodes) =
            snapshot_tree(&self.path, &self.payload, manifest, scratch, cancel)
                .map_err(Refusal::logged)?;
        if !self.unchanged() {
            return Err(Refusal::changed("Trash changed while reviewing its contents.").logged());
        }
        self.tree = Some(tree);
        self.nodes = nodes;
        self.bytes = bytes;
        Ok(bytes)
    }
    pub fn saved(&self) -> Result<String, Refusal> {
        let tree = self
            .tree
            .as_ref()
            .changed("Trash contents have not been reviewed.")
            .map_err(Refusal::logged)?;
        let (path, info) = (self.path.exact_text(), self.info.exact_text());
        Ok(format!(
            r#"{{"path":"{}","info":"{}","payload":"{}","metadata":"{}","start":{},"end":{},"nodes":{},"bytes":{}}}"#,
            escape(&path),
            escape(&info),
            self.payload.saved(),
            self.metadata.saved(),
            tree.start(),
            tree.end(),
            self.nodes,
            self.bytes
        ))
    }
    pub fn from_saved(text: &str, manifest: &Manifest) -> Result<Self, Refusal> {
        Self::read_saved(text, manifest).map_err(Refusal::logged)
    }
    fn read_saved(text: &str, manifest: &Manifest) -> Result<Self, Refusal> {
        Ok(Self {
            path: flea::bytename::exact(
                field_str(text, "path").changed("Missing Trash review path.")?,
            ),
            info: flea::bytename::exact(
                field_str(text, "info").changed("Missing Trash review metadata path.")?,
            ),
            payload: Identity::from_saved(
                &field_str(text, "payload").changed("Missing Trash review identity.")?,
            )?,
            metadata: Identity::from_saved(
                &field_str(text, "metadata").changed("Missing Trash metadata identity.")?,
            )?,
            nodes: field_usize(text, "nodes").changed("Missing Trash review file total.")?,
            bytes: field_usize(text, "bytes").changed("Missing Trash review byte total.")? as u64,
            tree: Some(
                manifest
                    .range(
                        field_usize(text, "start").changed("Missing Trash review start.")? as u64,
                        field_usize(text, "end").changed("Missing Trash review end.")? as u64,
                    )
                    .changed("Invalid Trash review range")?,
            ),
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
    pub fn unchanged(&self) -> bool {
        identity(&self.path).ok().as_ref() == Some(&self.payload)
            && identity(&self.info).ok().as_ref() == Some(&self.metadata)
    }
    pub fn contents_unchanged(&self, cancel: &Cancellation) -> Result<bool, Refusal> {
        if !self.unchanged() {
            return Ok(false);
        }
        let Some(tree) = &self.tree else {
            return Ok(true);
        };
        (|| {
            let files = open_dir(self.path.parent().changed("Missing Trash parent.")?)?;
            matches(
                tree,
                &files,
                self.path.file_name().changed("Missing Trash filename.")?,
                cancel,
            )
        })()
        .map_err(Refusal::logged)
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
