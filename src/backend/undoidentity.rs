// What a journal step remembers of an item, so a reversal touches only the item it made or moved.
use crate::backend::mountinfo::{fstype_for_dev, is_fuse_fstype};
use crate::backend::statx::fresh::{self, Share};
use crate::error::{from_io, FleaError};
use std::os::unix::fs::MetadataExt;

// An identity field for field: dev, inode, kind, length, mtime, ctime and birth time.
pub(crate) type IdentityParts = (
    u64,
    u64,
    u32,
    u64,
    (i64, i64),
    (i64, i64),
    Option<(u64, u32)>,
);

#[derive(Clone, Debug, PartialEq)]
pub struct ItemIdentity {
    dev: u64,
    ino: u64,
    kind: u32,
    len: u64,
    mtime: (i64, i64),
    pub(super) changed: (i64, i64),
    born: Option<(u64, u32)>,
}

impl ItemIdentity {
    pub fn record(meta: &std::fs::Metadata) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
            kind: meta.mode() & 0o170000,
            len: meta.len(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
            born: crate::backend::permissions::born_of(meta),
        }
    }
    // For a copy that cannot be told from another program's item. No item has such a change time, so nothing matches it.
    pub(crate) fn unproven(self) -> Self {
        Self {
            ino: 0,
            changed: (0, 0),
            born: None,
            ..self
        }
    }
    pub(crate) fn is_unproven(&self) -> bool {
        self.ino == 0 && self.changed == (0, 0)
    }
    // The same by the number the asker knows the item under.
    pub(crate) fn looked(meta: &std::fs::Metadata, ino: u64) -> Self {
        Self {
            ino,
            ..Self::record(meta)
        }
    }
    // The shared journal's wire form, field for field; the kind set it accepts is checked on read.
    pub(crate) fn to_parts(&self) -> IdentityParts {
        (
            self.dev,
            self.ino,
            self.kind,
            self.len,
            self.mtime,
            self.changed,
            self.born,
        )
    }
    pub(crate) fn from_parts(
        dev: u64,
        ino: u64,
        kind: u32,
        len: u64,
        mtime: (i64, i64),
        changed: (i64, i64),
        born: Option<(u64, u32)>,
    ) -> Self {
        Self {
            dev,
            ino,
            kind,
            len,
            mtime,
            changed,
            born,
        }
    }
    pub fn inspect(path: &std::path::Path) -> Result<Self, FleaError> {
        #[cfg(test)]
        crate::backend::opsprobe::table_read(path);
        Self::inspect_in(
            path,
            &crate::backend::iomount::mountinfo().unwrap_or_default(),
        )
    }
    // The same against a mount table the caller read once, so a pass over a thousand names does not read it a thousand times.
    pub fn inspect_in(path: &std::path::Path, body: &str) -> Result<Self, FleaError> {
        Self::inspect_with_links_in(path, body).map(|(id, _)| id)
    }
    // Reads item identity and link count in one lstat so batched moves can keep hard-linked files out of a batch.
    pub(crate) fn inspect_with_links_in(
        path: &std::path::Path,
        body: &str,
    ) -> Result<(Self, u64), FleaError> {
        let owned = path.to_path_buf();
        crate::backend::iomount::call_nofollow(path, body, "journal", move || {
            owned
                .symlink_metadata()
                .map(|meta| (Self::record(&meta), meta.nlink()))
                .map_err(|e| from_io("journal", &flea::bytename::path_text(&owned), &e))
        })
        .unwrap_or_else(Err)
    }
    // The shelf keeps its one-step journal in a file of its own, so it needs these four out of here.
    pub fn parts(&self) -> (u64, u64, u32) {
        (self.dev, self.ino, self.kind)
    }
    pub fn born(&self) -> Option<(u64, u32)> {
        self.born
    }
    // With no birth time on either side this stays the dev, inode and kind check it always was.
    pub fn same_item(&self, other: &Self) -> bool {
        #[cfg(test)]
        crate::backend::undoprobe::compare();
        self.dev == other.dev
            && self.ino == other.ino
            && self.kind == other.kind
            && !born_differs(self.born, other.born)
    }
    // A batched move removes its source only while it still holds the bytes its copy took.
    pub fn unchanged_for_move(&self, current: &Self) -> bool {
        self.unedited(current) && self.changed == current.changed
    }
    // A rename moves the ctime and nothing else, so an item read on both sides of one is judged without it.
    pub(crate) fn unedited(&self, current: &Self) -> bool {
        self.same_item(current) && self.len == current.len && self.mtime == current.mtime
    }
    // What an item is that Undo put back, for the older steps that name it. The Undo of an older copy deletes what its step names,
    // so only a proof counts. A copy to another drive tells what it published, and a renamed item keeps number, length and date.
    pub(crate) fn put_back(&self, published: Option<Self>, now: Self) -> Option<Self> {
        published.or_else(|| self.unedited(&now).then_some(now))
    }
    // Any write or mode change moves the ctime, and no call can set it back.
    pub(crate) fn changed_after(&self, was: &Self) -> bool {
        self.changed > was.changed
    }
    // sshfs numbers a hard-linked name anew, so an item read again under its new name is judged without its inode.
    pub(crate) fn same_content(&self, landed: &Self) -> bool {
        self.kind == landed.kind && self.len == landed.len && self.mtime == landed.mtime
    }
    // sshfs makes inode numbers up. A match here may rename an item or remove an empty folder, never delete a file: an equal replacement looks the same.
    pub(crate) fn renumbered(&self, now: &Self, mounts: &str) -> bool {
        self.dev == now.dev && self.same_content(now) && self.on_sshfs(mounts)
    }
    // Asked of the device, since a path inside sshfs may go through a link to a local folder.
    pub(crate) fn on_sshfs(&self, mounts: &str) -> bool {
        fstype_for_dev(self.dev, mounts).as_deref() == Some("fuse.sshfs")
    }
    pub(crate) fn share(&self, mounts: &str) -> Share {
        Share::on(self.dev, mounts)
    }
    // Undo owns its worker. Wait for the probe and its cleanup together, even through a server pause.
    pub(crate) fn asked_in(
        &self,
        path: &std::path::Path,
        mounts: &str,
        retry: &mut bool,
    ) -> Result<Self, FleaError> {
        self.share(mounts)
            .look(path, self.is_dir())
            .map(|(meta, ino)| Self::looked(&meta, ino))
            .map_err(|e| {
                // A second name left in doubt has its own error, never a retryable errno.
                *retry |= matches!(
                    e.raw_os_error(),
                    Some(
                        libc::ETIMEDOUT
                            | libc::ENOTCONN
                            | libc::ECONNRESET
                            | libc::ECONNABORTED
                            | libc::EHOSTUNREACH
                            | libc::ENETUNREACH
                            | libc::ESTALE
                            | libc::EIO
                            | libc::EPIPE
                    )
                );
                from_io("undo", &path.display().to_string(), &e)
            })
    }
    // The server probe can change ctime by briefly linking a file. Bind the fresh ctime to the same item and bytes.
    pub(crate) fn after_probe(self, path: &std::path::Path, share: Share) -> std::io::Result<Self> {
        if share != Share::Sshfs || self.is_dir() {
            return Ok(self);
        }
        let current = Self::record(&path.symlink_metadata()?);
        if !self.unedited(&current) {
            return Err(std::io::Error::other(fresh::TAKEN));
        }
        Ok(current)
    }

    pub(crate) fn on_fuse(&self, mounts: &str) -> bool {
        fstype_for_dev(self.dev, mounts)
            .as_deref()
            .is_some_and(is_fuse_fstype)
    }
    // A drive that another computer serves, so its numbers can come from a FUSE folder over there. A disk of this computer keeps its numbers.
    pub(crate) fn on_share(&self, mounts: &str) -> bool {
        fstype_for_dev(self.dev, mounts)
            .is_some_and(|kind| kind != "fuseblk" && crate::backend::netfs::inotify_blind(&kind))
    }
    // The file-type bits a merge walk reads without another stat: a folder landing on a folder merges.
    pub(crate) fn is_dir(&self) -> bool {
        self.kind == S_IFDIR
    }
    pub(crate) fn is_file(&self) -> bool {
        self.kind == libc::S_IFREG
    }
    pub(crate) fn is_symlink(&self) -> bool {
        self.kind == S_IFLNK
    }
    // What link(2) takes on every server: a file or a symlink, never a folder or a device.
    pub(crate) fn can_link(&self) -> bool {
        matches!(self.kind, S_IFREG | S_IFLNK)
    }
    pub(crate) fn len(&self) -> u64 {
        self.len
    }
}

// The directory bit of the file-type field ItemIdentity::record keeps.
const S_IFDIR: u32 = 0o040000;
const S_IFREG: u32 = 0o100000;
const S_IFLNK: u32 = 0o120000;

// A recreated file can reuse a freed inode, so unequal birth times split two items; a side with none cannot.
pub(crate) fn born_differs(was: Option<(u64, u32)>, now: Option<(u64, u32)>) -> bool {
    matches!((was, now), (Some(was), Some(now)) if was != now)
}

#[cfg(test)]
#[path = "undo_sshfs_tests.rs"]
mod sshfs_tests;

#[cfg(kani)]
#[path = "undoidentity_proofs.rs"]
mod proofs;
