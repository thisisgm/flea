// A held dentry proves which file the rename moved, even when FUSE renumbers its inode.
use super::*;
#[path = "inode_marks.rs"]
mod marks;
pub(super) use marks::InodeMarks;
#[cfg(kani)]
mod proofs;
const O_PATH: i32 = 0o10000000;
const MAX_REVIEW_HANDLES: usize = 256;
static HELD_REVIEW_HANDLES: AtomicUsize = AtomicUsize::new(0);

struct ReviewHold;
impl ReviewHold {
    fn take() -> Option<Self> {
        let limit = MAX_REVIEW_HANDLES;
        #[cfg(test)]
        let limit = hold_tests::limit(limit);
        HELD_REVIEW_HANDLES
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
                (held < limit).then_some(held + 1)
            })
            .ok()
            .map(|_| Self)
    }
}
impl Drop for ReviewHold {
    fn drop(&mut self) {
        HELD_REVIEW_HANDLES.fetch_sub(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod cache_tests;
#[cfg(test)]
#[path = "hold_tests.rs"]
mod hold_tests;

pub(super) struct FileClaim {
    held: File,
    expected: Identity,
    original: Option<PathBuf>,
    _review_hold: Option<ReviewHold>,
}

#[derive(PartialEq, Eq)]
enum StagedDentry {
    Live,
    Invalidated,
    // Its staged path is too long for the kernel to report.
    Unnamed,
    Other,
}

pub(super) fn changed() -> Refusal {
    Refusal::new(
        Outcome::ItemChanged,
        "Item changed after confirmation; no deletion attempted.",
    )
}

// A vanished item is a change; any other failure to hold it is reported as the system said it.
fn hold_failed(error: std::io::Error) -> Refusal {
    if error.kind() == ErrorKind::NotFound {
        return changed();
    }
    Refusal::os(
        Outcome::Prepare(Op::Delete),
        "Could not hold the item for deletion",
        &error,
    )
}

// A staged item that vanished is a change; a watch limit or permission error is reported as such.
fn watch_failed(error: std::io::Error) -> Refusal {
    if error.kind() == ErrorKind::NotFound {
        return changed();
    }
    Refusal::os(
        Outcome::ChildLeft,
        "Could not compare the staged item with the held one",
        &error,
    )
}

fn same_metadata(expected: &Identity, current: &Identity) -> bool {
    expected.dev == current.dev
        && expected.size == current.size
        && expected.mtime == current.mtime
        && expected.nanos == current.nanos
        && expected.mode == current.mode
}

impl FileClaim {
    pub(super) fn for_review(path: &Path, expected: &Identity) -> Result<Option<Self>, Refusal> {
        let parent_path = path.parent().ok_or_else(changed)?;
        if !retains(parent_path) {
            return Ok(None);
        }
        let Some(hold) = ReviewHold::take() else {
            return Ok(None);
        };
        let parent = open_dir(parent_path)?;
        let name = path.file_name().ok_or_else(changed)?;
        let mut claim = Self::open(&parent, name, expected)?;
        claim._review_hold = Some(hold);
        claim.original = Some(location(&parent)?.join(name));
        if !claim.unchanged() {
            return Err(changed());
        }
        Ok(Some(claim))
    }

    pub(super) fn open(parent: &File, name: &OsStr, expected: &Identity) -> Result<Self, Refusal> {
        let held = open_handle(parent, name)?;
        if Identity::of(&held.metadata().map_err(hold_failed)?) != *expected {
            return Err(changed());
        }
        Ok(Self {
            held,
            expected: expected.clone(),
            original: None,
            _review_hold: None,
        })
    }

    pub(super) fn duplicate(&self) -> Result<Self, Refusal> {
        Ok(Self {
            held: self.held.try_clone().map_err(hold_failed)?,
            expected: self.expected.clone(),
            original: self.original.clone(),
            _review_hold: None,
        })
    }

    pub(super) fn open_at(
        parent: &File,
        name: &OsStr,
        expected: &Identity,
    ) -> Result<Self, Refusal> {
        let mut claim = Self::open(parent, name, expected)?;
        claim.original = Some(location(parent)?.join(name));
        Ok(claim)
    }

    pub(super) fn open_directory_at(
        parent: &File,
        name: &OsStr,
        expected: &Identity,
        marks: &InodeMarks,
        watch: i32,
    ) -> Result<Self, Refusal> {
        let held = open_handle(parent, name)?;
        let current = Identity::of(&held.metadata().map_err(hold_failed)?);
        if !expected.directory()
            || expected.dev != current.dev
            || expected.mode != current.mode
            || marks.descriptor(held.as_raw_fd())? != watch
        {
            return Err(changed());
        }
        Ok(Self {
            held,
            expected: current,
            original: Some(location(parent)?.join(name)),
            _review_hold: None,
        })
    }

    pub(super) fn open_trash_directory(
        parent: &File,
        name: &OsStr,
        expected: &Identity,
    ) -> Result<Self, Refusal> {
        let path = fd_path(parent, name);
        let marks = InodeMarks::new()?;
        let watch = marks.path(&path)?;
        let held = open_handle(parent, name)?;
        if !reviewed_directory(&held, &path, expected, Some((&marks, watch)))? {
            return Err(changed());
        }
        Ok(Self {
            held,
            expected: expected.clone(),
            original: Some(location(parent)?.join(name)),
            _review_hold: None,
        })
    }

    pub(super) fn trash_source_matches(&self, parent: &File, name: &OsStr) -> Result<bool, Refusal> {
        self.source_matches_with(parent, name, true)
    }

    pub(super) fn matches_claim(&self, dir: &File, name: &OsStr) -> Result<bool, Refusal> {
        let path = fd_path(dir, name);
        let landed = staged_identity(&path).map_err(hold_failed)?;
        self.matches_staged(dir, name, &path, &landed, true)
    }

    fn matches_staged(
        &self,
        dir: &File,
        name: &OsStr,
        path: &Path,
        landed: &Identity,
        stable_read: bool,
    ) -> Result<bool, Refusal> {
        let held = Identity::of(&self.held.metadata().map_err(hold_failed)?);
        if !self.metadata_matches(landed) || !self.metadata_matches(&held) {
            return Ok(false);
        }
        let moved = self.moved_into(dir, name)?;
        if moved == StagedDentry::Other {
            return Ok(false);
        }
        // Exact identities bypass the kernel inode check for a live dentry, or for one the
        // kernel cannot name where no other file can take the held file's inode number.
        if !self.expected.directory()
            && stable_read
            && *landed == self.expected
            && held == self.expected
            && (moved == StagedDentry::Live
                || (moved == StagedDentry::Unnamed && !retains(&fd_path(dir, OsStr::new(".")))))
        {
            return Ok(true);
        }
        self.same_kernel_inode(path)
    }

    pub(super) fn matches_reader(&self, reader: &File) -> Result<bool, Refusal> {
        let current = Identity::of(&reader.metadata().map_err(hold_failed)?);
        let marks = InodeMarks::new()?;
        Ok(self.metadata_matches(&current)
            && self.kernel_mark(&marks)? == marks.descriptor(reader.as_raw_fd())?)
    }

    pub(super) fn expected(&self) -> &Identity {
        &self.expected
    }

    pub(super) fn kernel_mark(&self, marks: &InodeMarks) -> Result<i32, Refusal> {
        marks.descriptor(self.held.as_raw_fd())
    }

    fn metadata_matches(&self, current: &Identity) -> bool {
        if self.expected.directory() {
            self.expected.dev == current.dev && self.expected.mode == current.mode
        } else {
            same_metadata(&self.expected, current)
        }
    }

    pub(super) fn source_matches(&self, parent: &File, name: &OsStr) -> Result<bool, Refusal> {
        self.source_matches_with(parent, name, false)
    }

    fn source_matches_with(
        &self,
        parent: &File,
        name: &OsStr,
        renumbers: bool,
    ) -> Result<bool, Refusal> {
        if !self.unchanged() {
            return Ok(false);
        }
        let path = fd_path(parent, name);
        let current = identity(&path).map_err(hold_failed)?;
        if current == self.expected && !self.expected.directory() {
            return Ok(true);
        }
        Ok((self.expected.directory() || renumbers)
            && self.metadata_matches(&current)
            && self.same_kernel_inode(&path)?)
    }

    pub(super) fn held_directory(&self) -> Result<File, Refusal> {
        open_dir(&fd_path(&self.held, OsStr::new(".")))
    }

    pub(super) fn unchanged(&self) -> bool {
        self.original
            .as_ref()
            .is_none_or(|original| location(&self.held).ok().as_ref() == Some(original))
    }

    pub(super) fn remove(self, quarantine: &File) -> Result<(), Refusal> {
        self.remove_at(quarantine, OsStr::new("payload"))
    }

    pub(super) fn remove_at(self, quarantine: &File, name: &OsStr) -> Result<(), Refusal> {
        let path = fd_path(quarantine, name);
        let landed = staged_identity(&path).map_err(|_| changed())?;
        if !self.metadata_matches(&landed) {
            return Err(changed());
        }
        let current = staged_identity(&path).map_err(|_| changed())?;
        if !self.matches_staged(quarantine, name, &path, &current, current == landed)? {
            return Err(changed());
        }
        // Only this operation populates its private quarantine; no second staging rename is needed.
        if self.expected.directory() {
            std::fs::remove_dir(&path)
                .refuse(Outcome::ChildLeft, "Trash directory has surviving items")
        } else {
            std::fs::remove_file(&path)
                .refuse(Outcome::ChildLeft, "Trash child could not be removed")
        }
    }

    fn moved_into(&self, quarantine: &File, name: &OsStr) -> Result<StagedDentry, Refusal> {
        let held = match proc_link(&self.held) {
            Err(error) if error.kind() == ErrorKind::InvalidFilename => {
                return Ok(StagedDentry::Unnamed);
            }
            link => link.map_err(|_| changed())?,
        };
        let expected = location(quarantine)?.join(name);
        if held == expected {
            return Ok(StagedDentry::Live);
        }
        // The invalidated path records the dentry's last location.
        let mut invalidated = expected.into_os_string();
        invalidated.push(" (deleted)");
        Ok(if held.as_os_str() == invalidated {
            StagedDentry::Invalidated
        } else {
            StagedDentry::Other
        })
    }

    // Watch descriptors compare kernel inode objects, even if FUSE changes their reported numbers.
    pub(super) fn same_kernel_inode(&self, path: &Path) -> Result<bool, Refusal> {
        let marks = InodeMarks::new()?;
        Ok(self.kernel_mark(&marks)? == marks.path(path)?)
    }
}

// At least one read must still identify the reviewed directory. A watch ties alternate
// numbers to that inode and also detects a path swap after the directory was opened.
pub(super) fn reviewed_directory(
    directory: &File,
    path: &Path,
    expected: &Identity,
    proof: Option<(&InodeMarks, i32)>,
) -> Result<bool, Refusal> {
    let held = Identity::of(&directory.metadata().changed("Trash folder unreadable")?);
    let Some((marks, watch)) = proof else {
        return Ok(held == *expected);
    };
    let named = identity(path).changed("Trash folder unreadable")?;
    Ok((held == *expected || named == *expected)
        && same_metadata(expected, &held)
        && same_metadata(expected, &named)
        && marks.descriptor(directory.as_raw_fd())? == watch
        && marks.path(path)? == watch)
}

fn open_handle(parent: &File, name: &OsStr) -> Result<File, Refusal> {
    #[cfg(test)]
    if let Some(error) = hold_tests::open_error() {
        return Err(hold_failed(error));
    }
    OpenOptions::new()
        .read(true)
        .custom_flags(O_PATH | O_NOFOLLOW)
        .open(fd_path(parent, name))
        .map_err(hold_failed)
}

#[cfg(test)]
pub(super) fn simulated_fuse() -> bool {
    super::claim_tests::simulated_fuse()
        || hold_tests::simulated_fuse()
        || super::directory_tests::simulated_fuse()
        || super::rename::simulated_fuse()
        || super::gvfs_claim::simulated_gvfs()
}

pub(super) fn retains(parent: &Path) -> bool {
    let magic = crate::backend::fsinfo::magic_of(parent);
    let retain = magic.is_none() || magic == Some(crate::backend::copyread::FUSE_MAGIC);
    #[cfg(test)]
    let retain = retain || simulated_fuse();
    retain
}

fn staged_identity(path: &Path) -> std::io::Result<Identity> {
    let result = identity(path);
    #[cfg(test)]
    let result = cache_tests::read(path, result);
    result
}

fn location(file: &File) -> Result<PathBuf, Refusal> {
    proc_link(file).map_err(|_| changed())
}
fn proc_link(file: &File) -> std::io::Result<PathBuf> {
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}
