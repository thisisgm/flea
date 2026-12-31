use super::super::file_claim::{changed, FileClaim, InodeMarks};
use super::*;
use crate::backend::opsreq::destdir::{
    is_held, open_or_create_held_parent_tracking, WalkError, SYMLINK_REFUSED,
};

impl PathReview {
    // Moving a FUSE directory can replace every child's kernel inode, so only empty nodes are claimed.
    pub(super) fn remove_directory(
        &self,
        parent: &File,
        name: &OsStr,
        quarantine: &File,
        held: &FileClaim,
        gvfs: Option<(&str, &mut Recovery)>,
        before_claim: impl FnOnce(),
    ) -> Result<(), Refusal> {
        before_claim();
        DirectoryRemoval {
            path: &self.path,
            tree: &self.tree,
            parent,
            name,
            quarantine,
            held,
        }
        .remove(gvfs, &Cancellation::default(), || {})
    }
}

impl Reviewed {
    pub(in crate::backend::trashdelete) fn remove_held_tree(
        &self,
        parent: &File,
        quarantine: &File,
        held: &FileClaim,
        cancel: &Cancellation,
        on_node: impl FnMut(),
    ) -> Result<(), Refusal> {
        let name = self.path.file_name().changed("Invalid Trash filename.")?;
        let tree = self
            .tree
            .as_ref()
            .changed("Trash contents have not been reviewed.")?;
        DirectoryRemoval {
            path: &self.path,
            tree,
            parent,
            name,
            quarantine,
            held,
        }
        .remove(None, cancel, on_node)
    }
}

struct DirectoryRemoval<'a> {
    path: &'a Path,
    tree: &'a Records,
    parent: &'a File,
    name: &'a OsStr,
    quarantine: &'a File,
    held: &'a FileClaim,
}

impl DirectoryRemoval<'_> {
    fn remove(
        self,
        mut gvfs: Option<(&str, &mut Recovery)>,
        cancel: &Cancellation,
        mut on_node: impl FnMut(),
    ) -> Result<(), Refusal> {
        let Self {
            parent,
            name,
            quarantine,
            held,
            ..
        } = self;
        let marks = InodeMarks::new()?;
        let mut directories = BTreeMap::new();
        if !held.unchanged()
            || !match_tree(
                self.tree,
                parent,
                name,
                cancel,
                Some((&marks, &mut directories)),
            )?
            || directories.get(Path::new("")).copied() != Some(held.kernel_mark(&marks)?)
        {
            return Err(changed());
        }
        let mut offset = self.tree.end();
        let mut emptying = super::super::lend::Emptying::new(self.tree);
        let mut place = super::super::gvfs_claim::ClaimPlace::Quarantine;
        let mut deleted_any = false;
        let result = (|| {
            while let Some(bytes) = self
                .tree
                .previous(&mut offset)
                .changed("Trash review unreadable")?
            {
                if !held.unchanged() {
                    return Err(changed());
                }
                cancel.check().map_err(Refusal::cancelled)?;
                let node = Node::decode(&bytes)?;
                let (node_parent, node_name) = parent_at(parent, name, &node.relative)?;
                if !node.relative.as_os_str().is_empty() {
                    let ancestor = node.relative.parent().ok_or_else(changed)?;
                    let expected = directories.get(ancestor).ok_or_else(changed)?;
                    if marks.descriptor(node_parent.as_raw_fd())? != *expected {
                        return Err(changed());
                    }
                }
                let holder = emptying.holder(&node.relative, &node_parent, quarantine, true);
                let proof = directories
                    .get(&node.relative)
                    .map(|watch| (&marks, *watch));
                let slot = super::super::gvfs_claim::ClaimSlot {
                    quarantine,
                    offset: offset - self.tree.start(),
                    fallback: gvfs.as_mut().map(|(prefix, journal)| {
                        super::super::gvfs_claim::SameDirFallback {
                            prefix,
                            source: self.path,
                            place: &mut place,
                            journal,
                        }
                    }),
                };
                node.claim_remove_held(&node_parent, &node_name, slot, proof, Some(holder))?;
                deleted_any = true;
                on_node();
            }
            Ok(())
        })();
        result.map_err(|error| {
            if deleted_any && !matches!(error.outcome(), Outcome::Stuck(..)) {
                error.wrap(Outcome::PartialAtOriginal)
            } else {
                error
            }
        })
    }
}

impl Reviewed {
    pub(in crate::backend::trashdelete) fn restore_directory(
        original: &Path,
        destination: &Path,
        ticket: Option<&recovery::batch::Ticket>,
        missing_ancestors: impl FnOnce(&Path) -> Vec<PathBuf>,
    ) -> Result<File, Refusal> {
        let parent = destination
            .parent()
            .changed("Original parent is missing.")?;
        // A gone original folder is recreated first, as undo and gio restore do.
        let unopened = |e: std::io::Error| {
            Refusal::os(
                Outcome::Blocked,
                &format!("Could not open original location {}", destination.display()),
                &e,
            )
        };
        // A held folder is reached through its own descriptor, walking child folders one by one without following links,
        // and recording the deepest existing ancestor plus every newly created ancestor in the batch ticket.
        let directory = if is_held(original) {
            let mut touch = |dir: File| {
                if let Some(ticket) = ticket {
                    ticket.touch_dir_owned(dir);
                }
            };
            let track = ticket.is_some_and(recovery::batch::Ticket::tracks_dirs);
            let on_dir: Option<&mut dyn FnMut(File)> = track.then_some(&mut touch);
            match open_or_create_held_parent_tracking(original, on_dir) {
                Ok(Some((dir, _))) => dir,
                Ok(None) => return Err(unopened(std::io::Error::from(std::io::ErrorKind::NotFound))),
                Err(WalkError::Symlink) => return Err(Refusal::new(Outcome::Blocked, SYMLINK_REFUSED)),
                Err(WalkError::NotFound) => {
                    return Err(unopened(std::io::Error::from(std::io::ErrorKind::NotFound)))
                }
                Err(WalkError::Io(e)) => return Err(unopened(e)),
            }
        } else {
            // Every folder made here is recorded before the move, so a refused item still leaves it for the batch to sync.
            let created = match ticket {
                Some(t) if t.tracks_dirs() && !parent.exists() => missing_ancestors(parent),
                _ => Vec::new(),
            };
            let touch = |dir: &PathBuf| -> Result<(), Refusal> {
                let path = dir.canonicalize().map_err(unopened)?;
                let dir = open_dir(&path).map_err(|refusal| refusal.wrap(Outcome::Blocked))?;
                if let Some(ticket) = ticket {
                    ticket.touch_dir_owned(dir);
                }
                Ok(())
            };
            // The folder that was already there opens first: one that cannot be synced gets nothing new.
            created.last().map_or(Ok(()), touch)?;
            let made = std::fs::create_dir_all(parent).and_then(|()| parent.canonicalize());
            let touched: Vec<_> = created
                .iter()
                .filter(|dir| dir.exists())
                .map(touch)
                .collect();
            let destination_parent = made.map_err(unopened)?;
            touched.into_iter().collect::<Result<(), _>>()?;
            open_dir(&destination_parent).map_err(|refusal| refusal.wrap(Outcome::Blocked))?
        };
        Ok(directory)
    }
}

// A review that cannot be stored refuses the deletion before it starts, whatever the disk said.
fn stored<T>(result: Result<T, String>, what: &str) -> Result<T, Refusal> {
    result
        .refuse(Outcome::Prepare(Op::Delete), what)
        .map_err(|refusal| refusal.because("the review could not be saved"))
}

impl Reviewed {
    pub(in crate::backend::trashdelete) fn snapshot_tree(
        path: &Path,
        payload: &Identity,
        manifest: &mut Manifest,
        scratch: &Path,
        cancel: &Cancellation,
    ) -> Result<(Records, u64, usize), Refusal> {
        let parent = path.parent().changed("Missing Trash parent.")?;
        let files = open_dir(parent)?;
        let name = path.file_name().changed("Missing Trash filename.")?;
        let mut queue = stored(Manifest::new(scratch), "Could not start the Trash review")?;
        let marks = (payload.directory() && file_claim::retains(parent))
            .then(InodeMarks::new)
            .transpose()?;
        let mut watches = BTreeMap::new();
        if let Some(marks) = &marks {
            watches.insert(PathBuf::new(), marks.path(&fd_path(&files, name))?);
        }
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
        while let Some(record) =
            stored(waiting.next(&mut cursor), "Could not read the Trash review")?
        {
            cancel.check().map_err(Refusal::said)?;
            let mut node = Node::decode(&record)?;
            let (parent, entry_name) = parent_at(&files, name, &node.relative)?;
            if let Some(marks) = &marks
                && let Some(ancestor) = node.relative.parent()
                && watches.get(ancestor).copied() != Some(marks.descriptor(parent.as_raw_fd())?)
            {
                return Err(Refusal::changed("Trash directory changed while reviewing it."));
            }
            if (!node.directory() || marks.is_none())
                && identity_at(&parent, &entry_name)
                    .changed("Trash item unreadable while reviewing")?
                    != node.identity
            {
                return Err(Refusal::changed("Trash changed while reviewing its contents."));
            }
            cancel.note_progress();
            if node.directory() {
                let path = fd_path(&parent, &entry_name);
                let proof = marks.as_ref().zip(watches.get(&node.relative).copied());
                let directory = open_dir(&path)?;
                let check = || {
                    if !reviewed_directory(&directory, &path, &node.identity, proof)? {
                        return Err(Refusal::changed("Trash directory changed while reviewing it."));
                    }
                    Ok(())
                };
                check()?;
                cancel.note_progress();
                for entry in std::fs::read_dir(fd_path(&directory, OsStr::new(".")))
                    .changed("Could not read a Trash folder")?
                {
                    cancel.check().map_err(Refusal::said)?;
                    let child_name = entry.changed("Could not read a Trash folder entry")?.file_name();
                    let child = Node {
                        relative: node.relative.join(&child_name),
                        identity: identity_at(&directory, &child_name)
                            .changed("Trash item unreadable while reviewing")?,
                        children: 0,
                    };
                    cancel.note_progress();
                    if let Some(marks) = &marks
                        && child.directory()
                    {
                        watches.insert(
                            child.relative.clone(),
                            marks.path(&fd_path(&directory, &child_name))?,
                        );
                    }
                    stored(
                        queued.push(&mut queue, child.encode()),
                        "Could not write the Trash review",
                    )?;
                    node.children += 1;
                }
                // The walk may reach these next, so the queue holds every child before the folder is done.
                stored(queued.flush(&mut queue), "Could not write the Trash review")?;
                waiting.grow(&queue);
                check()?;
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
        let mut checked = BTreeMap::new();
        if !match_tree(
            &tree,
            &files,
            name,
            cancel,
            marks.as_ref().map(|marks| (marks, &mut checked)),
        )? || watches != checked
        {
            return Err(Refusal::changed(
                "Trash changed while reviewing its contents.",
            ));
        }
        Ok((tree, bytes, nodes))
    }
}

impl Reviewed {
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
        if identity(&self.info).ok().as_ref() != Some(&self.metadata) {
            return Err(Refusal::changed("Trash changed while reviewing its contents.").logged());
        }
        self.tree = Some(tree);
        self.nodes = nodes;
        self.bytes = bytes;
        Ok(bytes)
    }
}
