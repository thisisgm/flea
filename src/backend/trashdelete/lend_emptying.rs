// The folder a removal is emptying, found in the review only once the kernel refuses to move an item out of it.
use super::*;
use crate::backend::trashmanifest::Reader;

// The folder an item leaves or goes back to: one recovery matched, or the one a removal is emptying.
pub(in crate::backend::trashdelete) enum Holder<'a> {
    Reviewed(Folder),
    Emptying {
        emptying: &'a mut Emptying,
        relative: &'a Path,
        parent: &'a File,
        quarantine: &'a File,
        marked: bool,
    },
}
impl Holder<'_> {
    pub(super) fn folder(&mut self) -> Option<&mut Folder> {
        match self {
            Self::Reviewed(folder) => Some(folder),
            Self::Emptying {
                emptying,
                relative,
                parent,
                quarantine,
                marked,
            } => emptying.folder(relative, parent, quarantine, *marked),
        }
    }
}

// The folder the removal is emptying. Records are breadth-first, so walking back meets each parent in turn.
pub(in crate::backend::trashdelete) struct Emptying {
    reader: Reader,
    start: u64,
    offset: u64,
    of: Option<PathBuf>,
    folder: Option<Folder>,
}
impl Emptying {
    pub(in crate::backend::trashdelete) fn new(tree: &Records) -> Self {
        Self {
            reader: tree.reader(),
            start: tree.start(),
            offset: tree.end(),
            of: None,
            folder: None,
        }
    }
    // Leaving a folder gives its bit back before the folder itself is checked and claimed.
    // `marked`: the caller matched the kernel inode, whose number a FUSE mount may have changed since the review.
    pub(in crate::backend::trashdelete) fn holder<'a>(
        &'a mut self,
        relative: &'a Path,
        parent: &'a File,
        quarantine: &'a File,
        marked: bool,
    ) -> Holder<'a> {
        if self.of.is_some() && self.of.as_deref() != relative.parent() {
            self.of = None;
            self.folder = None;
        }
        Holder::Emptying {
            emptying: self,
            relative,
            parent,
            quarantine,
            marked,
        }
    }
    // Reached only from a refused rename, and once for each folder, so a writable tree costs no call here.
    fn folder(
        &mut self,
        relative: &Path,
        parent: &File,
        quarantine: &File,
        marked: bool,
    ) -> Option<&mut Folder> {
        let of = relative.parent()?;
        if self.of.is_none() {
            self.of = Some(of.to_path_buf());
            self.folder = self.look_up(of, parent, quarantine, marked);
        }
        self.folder.as_mut()
    }
    fn look_up(
        &mut self,
        of: &Path,
        parent: &File,
        quarantine: &File,
        marked: bool,
    ) -> Option<Folder> {
        #[cfg(test)]
        tests::looked_up();
        let current = Identity::of(&parent.metadata().ok()?);
        if !current.locked() {
            return None;
        }
        // A record that cannot be read lends nothing, so the kernel's refusal stands.
        let (reviewed, at) = self.review_of(of).map_err(Refusal::logged).ok()?;
        let dir = parent.try_clone().ok()?;
        if marked {
            Folder::marked(dir, &reviewed, at, quarantine)
        } else {
            Folder::reviewed(dir, &reviewed, at, quarantine)
        }
    }
    fn review_of(&mut self, folder: &Path) -> Result<(Identity, u64), Refusal> {
        loop {
            let bytes = self
                .reader
                .previous(&mut self.offset)
                .changed("Trash review unreadable")?
                .changed("Trash child has no reviewed folder.")?;
            let node = Node::decode(&bytes)?;
            if node.relative == folder {
                return Ok((node.identity, self.offset - self.start));
            }
        }
    }
}
