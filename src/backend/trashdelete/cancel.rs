// Trash reviews and cancellable removal share the same tree checks.
use super::file_claim::Claimed;
use super::*;

#[cfg(test)]
thread_local! {
    static MATCH_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
#[cfg(test)]
pub(super) fn match_walks() -> usize {
    MATCH_WALKS.with(|walks| walks.get())
}

pub(super) fn matches(
    tree: &Records,
    base: &File,
    root: &OsStr,
    cancel: &Cancellation,
) -> Result<bool, Refusal> {
    match_tree(tree, base, root, cancel, None)
}

pub(super) fn match_tree(
    tree: &Records,
    base: &File,
    root: &OsStr,
    cancel: &Cancellation,
    mut marks: Option<(&InodeMarks, &mut BTreeMap<PathBuf, i32>)>,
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
        if let Some((marks, watches)) = &marks
            && let Some(ancestor) = node.relative.parent()
            && watches.get(ancestor).copied() != Some(marks.descriptor(parent.as_raw_fd())?)
        {
            return Ok(false);
        }
        if (!node.directory() || marks.is_none())
            && identity_at(&parent, &name).ok().as_ref() != Some(&node.identity)
        {
            return Ok(false);
        }
        cancel.note_progress();
        if node.directory() {
            let path = fd_path(&parent, &name);
            let proof = marks
                .as_ref()
                .map(|(marks, _)| marks.path(&path).map(|watch| (*marks, watch)))
                .transpose()?;
            let directory = open_dir(&path)?;
            cancel.note_progress();
            let mut children = 0;
            for entry in std::fs::read_dir(fd_path(&directory, OsStr::new(".")))
                .changed("Could not read a Trash folder")?
            {
                cancel.check().map_err(Refusal::cancelled)?;
                entry.changed("Could not read a Trash folder entry")?;
                cancel.note_progress();
                children += 1;
            }
            let unchanged = match proof {
                Some(proof) => reviewed_directory(&directory, &path, &node.identity, Some(proof))?,
                None => identity_at(&parent, &name).ok().as_ref() == Some(&node.identity),
            };
            if children != node.children || !unchanged {
                return Ok(false);
            }
            if let Some((_, watches)) = &mut marks
                && let Some((_, watch)) = proof
            {
                watches.insert(node.relative, watch);
            }
            cancel.note_progress();
        }
    }
    Ok(true)
}

pub(super) fn remove_tree(tree: &Records, quarantine: &File, refused: Refusal) -> Result<(), Refusal> {
    remove_tree_cancellable(
        tree,
        quarantine,
        refused,
        &Cancellation::default(),
        &mut || {},
    )
}

pub(super) fn remove_tree_cancellable(
    tree: &Records,
    quarantine: &File,
    refused: Refusal,
    cancel: &Cancellation,
    on_node: &mut impl FnMut(),
) -> Result<(), Refusal> {
    // matches() counts children: identity alone is blind to a same-tick arrival that keeps size and mtime.
    if !matches(tree, quarantine, OsStr::new("payload"), cancel)? {
        return Err(refused);
    }
    let (mut reader, mut offset) = (tree.reader(), tree.end());
    let mut emptying = super::lend::Emptying::new(tree);
    let mut deleted_any = false;
    while let Some(bytes) = reader
        .previous(&mut offset)
        .changed("Trash review unreadable")?
    {
        cancel.check().map_err(|text| {
            let refusal = Refusal::cancelled(text);
            if deleted_any {
                refusal.wrap(Outcome::Partial(Op::Delete))
            } else {
                refusal
            }
        })?;
        let node = Node::decode(&bytes)?;
        let (parent, child_name) = parent_at(quarantine, OsStr::new("payload"), &node.relative)?;
        let at = offset - tree.start();
        let holder = emptying.holder(&node.relative, &parent, quarantine, false);
        node.claim_remove(&parent, &child_name, quarantine, at, Some(holder))?;
        deleted_any = true;
        on_node();
    }
    Ok(())
}

impl Reviewed {
    pub fn reviewed_nodes(&self) -> usize {
        self.nodes
    }
    pub fn reviewed_bytes(&self) -> u64 {
        self.bytes
    }

    pub fn delete_cancellable(
        &self,
        recovery_root: &Path,
        cancel: &Cancellation,
        mut on_node: impl FnMut(),
    ) -> Result<(), Refusal> {
        cancel.check().map_err(Refusal::cancelled)?;
        self.tree
            .as_ref()
            .changed("Trash contents have not been reviewed.")
            .map_err(Refusal::logged)?;
        self.claimed(Op::Delete, recovery_root, None, || {}, |claimed| {
            self.delete_claimed(claimed, cancel, &mut on_node)
        })
    }

    pub(super) fn delete_claimed(
        &self,
        claimed: &Claimed<'_>,
        cancel: &Cancellation,
        on_node: &mut impl FnMut(),
    ) -> Result<(), Refusal> {
        let tree = self
            .tree
            .as_ref()
            .changed("Trash contents have not been reviewed.")?;
        match claimed.payload_hold {
            Some(held) if claimed.in_place => {
                self.remove_held_tree(claimed.files, claimed.quarantine, held, cancel, on_node)
            }
            Some(held) => {
                cancel.check().map_err(Refusal::cancelled)?;
                let mut offset = tree.start();
                let node = tree
                    .next(&mut offset)
                    .changed("Trash review unreadable")?
                    .changed("Trash contents have not been reviewed.")?;
                let node = Node::decode(&node)?;
                if node.identity != self.payload || offset != tree.end() {
                    return Err(Refusal::changed("Trash contents changed after review."));
                }
                held.duplicate()?.remove(claimed.quarantine)?;
                on_node();
                Ok(())
            }
            None => remove_tree_cancellable(
                tree,
                claimed.quarantine,
                Refusal::new(
                    Outcome::NothingDeleted,
                    "Trash contents changed; no deletion attempted.",
                ),
                cancel,
                on_node,
            ),
        }
    }
}

impl Reviewed {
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
}

impl Reviewed {
    pub fn unchanged(&self) -> bool {
        if identity(&self.info).ok().as_ref() != Some(&self.metadata) {
            return false;
        }
        if identity(&self.path).ok().as_ref() == Some(&self.payload) {
            return true;
        }
        (|| {
            let parent = self.path.parent().changed("Missing Trash parent.")?;
            if !self.payload.directory() || !file_claim::retains(parent) {
                return Ok(false);
            }
            let name = self.path.file_name().changed("Invalid Trash filename.")?;
            file_claim::FileClaim::open_trash_directory(&open_dir(parent)?, name, &self.payload)
                .map(|_| true)
        })()
        .unwrap_or(false)
    }
    pub fn contents_unchanged(&self, cancel: &Cancellation) -> Result<bool, Refusal> {
        if !self.unchanged() {
            return Ok(false);
        }
        let Some(tree) = &self.tree else {
            return Ok(true);
        };
        (|| {
            let parent = self.path.parent().changed("Missing Trash parent.")?;
            let files = open_dir(parent)?;
            let marks = (self.payload.directory() && file_claim::retains(parent))
                .then(InodeMarks::new)
                .transpose()?;
            let mut watches = BTreeMap::new();
            match_tree(
                tree,
                &files,
                self.path.file_name().changed("Missing Trash filename.")?,
                cancel,
                marks.as_ref().map(|marks| (marks, &mut watches)),
            )
        })()
        .map_err(Refusal::logged)
    }
}
