// A held dentry proves which file the rename moved, even when FUSE renumbers its inode.
use super::*;
#[path = "inode_marks.rs"]
mod marks;
pub(super) use marks::InodeMarks;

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

    pub(super) fn trash_source_matches(&self, parent: &File, name: &OsStr) -> bool {
        self.source_matches(parent, name).unwrap_or(false)
            && (self.expected.directory()
                || self
                    .same_kernel_inode(&fd_path(parent, name))
                    .unwrap_or(false))
    }

    pub(super) fn matches_claim(&self, dir: &File, name: &OsStr) -> Result<bool, Refusal> {
        let path = fd_path(dir, name);
        let landed = staged_identity(&path).map_err(|_| changed())?;
        let held = Identity::of(&self.held.metadata().map_err(hold_failed)?);
        Ok(self.metadata_matches(&landed)
            && self.metadata_matches(&held)
            && self.moved_into(dir, name)?
            && self.same_kernel_inode(&path)?)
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
        if !self.unchanged() {
            return Ok(false);
        }
        let path = fd_path(parent, name);
        let current = identity(&path).map_err(|_| changed())?;
        if self.expected.directory() {
            Ok(self.metadata_matches(&current) && self.same_kernel_inode(&path)?)
        } else {
            Ok(current == self.expected)
        }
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
        if (self.original.is_some() || landed != self.expected)
            && !self.moved_into(quarantine, name)?
        {
            return Err(changed());
        }
        // Mounts that renumber on rename keep the kernel inode, so a changed number always needs that proof.
        let renumbered = landed != self.expected;
        if renumbered && !self.expected.directory() {
            let held_metadata = Identity::of(&self.held.metadata().map_err(|_| changed())?);
            if !self.metadata_matches(&held_metadata) {
                return Err(changed());
            }
        }
        let needs_inode_proof = self.expected.directory() || renumbered;
        let current = staged_identity(&path).map_err(|_| changed())?;
        if (needs_inode_proof || current != landed)
            && (!self.metadata_matches(&current) || !self.same_kernel_inode(&path)?)
        {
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

    fn moved_into(&self, quarantine: &File, name: &OsStr) -> Result<bool, Refusal> {
        let held = location(&self.held)?;
        let folder = location(quarantine)?;
        let expected = folder.join(name);
        if held == expected {
            return Ok(true);
        }
        // FUSE invalidates the renamed dentry; proc still identifies its last location.
        let mut invalidated = expected.into_os_string();
        invalidated.push(" (deleted)");
        Ok(held.as_os_str() == invalidated)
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
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).map_err(|_| changed())
}

pub(super) struct Claimed<'a> {
    pub(super) quarantine: &'a File,
    pub(super) files: &'a File,
    pub(super) in_place: bool,
    pub(super) payload_hold: Option<&'a FileClaim>,
    pub(super) metadata_hold: Option<&'a FileClaim>,
}

impl Claimed<'_> {
    pub(super) fn matches_payload(&self, expected: &Identity) -> Result<bool, Refusal> {
        Self::matches(self.quarantine, "payload", self.payload_hold, expected)
    }

    pub(super) fn matches_metadata(&self, expected: &Identity) -> Result<bool, Refusal> {
        Self::matches(self.quarantine, "metadata", self.metadata_hold, expected)
    }

    fn matches(
        dir: &File,
        name: &str,
        hold: Option<&FileClaim>,
        expected: &Identity,
    ) -> Result<bool, Refusal> {
        let name = OsStr::new(name);
        match hold {
            Some(held) => held.matches_claim(dir, name),
            None => Ok(identity(&fd_path(dir, name)).ok().as_ref() == Some(expected)),
        }
    }

    pub(super) fn matches_reader(&self, reader: &File, expected: &Identity) -> Result<bool, Refusal> {
        if let Some(held) = self.metadata_hold {
            return held.matches_reader(reader);
        }
        let metadata = reader.metadata().changed("Claimed Trash metadata unreadable")?;
        Ok(Identity::of(&metadata) == *expected)
    }
}
