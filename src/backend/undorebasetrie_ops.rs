// Mutation, copy-on-write subtree sharing, and directory-symlink resolution for PathTrie.
use super::super::sym::{push_components, MAX_SYMLINK_HOPS};
use super::{
    attach, detach, has_parent_dir, note_link_visit, path_components, Node, Origin, PathTrie,
};
use crate::backend::opsreq::destdir::spelled;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;

impl PathTrie {
    pub(in super::super) fn set_live(&mut self, path: &Path, target: PathBuf, mark_created: bool) {
        let comps = path_components(path);
        if !comps.is_empty() {
            attach(
                &mut self.root,
                &comps,
                Node::live(target, mark_created),
                false,
            );
        }
    }

    pub(in super::super) fn set_live_parts(
        &mut self,
        dir: &Path,
        name: &OsStr,
        target: PathBuf,
        mark_created: bool,
    ) {
        let mut comps = path_components(dir);
        comps.push(name);
        attach(
            &mut self.root,
            &comps,
            Node::live(target, mark_created),
            false,
        );
    }

    pub(in super::super) fn set_nonlink(&mut self, path: &Path, origin: Origin) {
        let comps = path_components(path);
        if comps.is_empty() {
            return;
        }
        if self
            .effective_origin_comps(&comps[..comps.len() - 1])
            .is_some()
        {
            attach(&mut self.root, &comps, Node::nonlink(origin), true);
        } else {
            let _ = detach(&mut self.root, &comps, true);
        }
    }

    pub(in super::super) fn remove_live(&mut self, path: &Path) {
        if !self.has_links() {
            return;
        }
        let comps = path_components(path);
        if self.get_arc_comps(&comps).is_some_and(|n| n.is_live()) {
            let _ = detach(&mut self.root, &comps, false);
        }
    }

    pub(in super::super) fn clear_link_parts(&mut self, dir: &Path, name: &OsStr) {
        if !self.has_links() {
            return;
        }
        let mut comps = path_components(dir);
        if self
            .get_arc_comps(&comps)
            .filter(|n| n.direct_links > 0)
            .and_then(|n| n.children.get(name))
            .is_some_and(|n| n.is_live())
        {
            comps.push(name);
            let _ = detach(&mut self.root, &comps, false);
        }
    }

    pub(in super::super) fn expire_subtree(&mut self, path: &Path, track_origins: bool) {
        if !track_origins && !self.has_links() {
            return;
        }
        let comps = path_components(path);
        if comps.is_empty() {
            return;
        }
        if !track_origins {
            let removed = detach(&mut self.root, &comps, false);
            note_link_visit(removed.as_ref());
            return;
        }
        self.set_nonlink(path, Origin::Absent);
    }

    fn attach_or_clear_links(&mut self, to_comps: &[&OsStr], node: Option<Arc<Node>>) {
        note_link_visit(node.as_ref());
        match node {
            Some(arc) => {
                attach(&mut self.root, to_comps, arc, false);
            }
            None => {
                let old = detach(&mut self.root, to_comps, false);
                note_link_visit(old.as_ref());
            }
        }
    }

    // Detaches `from` and attaches it at `to` in O(depth), carrying its subtree and materialized origin.
    pub(in super::super) fn move_subtree(&mut self, from: &Path, to: &Path, track_origins: bool) {
        if to.strip_prefix(from).is_ok() || (!track_origins && !self.has_links()) {
            return;
        }
        let (from_comps, to_comps) = (path_components(from), path_components(to));
        if from_comps.is_empty() || to_comps.is_empty() {
            return;
        }
        if !track_origins {
            let moved = detach(&mut self.root, &from_comps, false);
            return self.attach_or_clear_links(&to_comps, moved);
        }
        let eff_from = self.effective_origin_comps(&from_comps);
        let mut moved = detach(&mut self.root, &from_comps, true).unwrap_or_default();
        if moved.origin == Origin::Inherit {
            Arc::make_mut(&mut moved).origin = match eff_from {
                Some(d) => Origin::Disk(Arc::new(d)),
                None => Origin::Created,
            };
        }
        if self
            .effective_origin_comps(&from_comps[..from_comps.len() - 1])
            .is_some()
        {
            attach(
                &mut self.root,
                &from_comps,
                Node::nonlink(Origin::Absent),
                true,
            );
        }
        attach(&mut self.root, &to_comps, moved, true);
    }

    // Shares `from`'s subtree via copy-on-write Arc::clone into `to` in O(depth) with zero recursive node clones.
    pub(in super::super) fn copy_subtree(&mut self, from: &Path, to: &Path, track_origins: bool) {
        if to.strip_prefix(from).is_ok() || (!track_origins && !self.has_links()) {
            return;
        }
        let (from_comps, to_comps) = (path_components(from), path_components(to));
        if from_comps.is_empty() || to_comps.is_empty() {
            return;
        }
        if !track_origins {
            let copied = self.get_arc_comps(&from_comps).map(Arc::clone);
            return self.attach_or_clear_links(&to_comps, copied);
        }
        let eff_from = self.effective_origin_comps(&from_comps);
        let mut copied = self
            .get_arc_comps(&from_comps)
            .map(Arc::clone)
            .unwrap_or_default();
        if copied.origin == Origin::Inherit {
            Arc::make_mut(&mut copied).origin = match eff_from {
                Some(d) => Origin::Disk(Arc::new(d)),
                None => Origin::Created,
            };
        }
        attach(&mut self.root, &to_comps, copied, true);
    }

    // Resolves directory symlinks in O(depth) per hop using a live node cursor, capped at MAX_SYMLINK_HOPS,
    // collapsing `..` only after any preceding symlink has been resolved.
    pub(in super::super) fn resolve_dir<'a>(&self, dir: &'a Path) -> Cow<'a, Path> {
        let norm = spelled(dir);
        if !norm.is_absolute() || (!self.has_links() && !has_parent_dir(norm.as_ref())) {
            return norm;
        }
        let mut init = Vec::new();
        push_components(norm.as_ref(), &mut init);
        let mut queue: VecDeque<OsString> = init.into();
        let (mut cur, mut node, mut changed, mut hops) =
            (PathBuf::new(), Some(self.root.as_ref()), false, 0usize);
        while let Some(part) = queue.pop_front() {
            if part == "/" {
                cur = PathBuf::from("/");
                node = Some(self.root.as_ref());
                continue;
            }
            if part == ".." {
                changed = true;
                cur.pop();
                node = if self.has_links() {
                    self.get_node(&cur)
                } else {
                    None
                };
                continue;
            }
            if part == "." || part.is_empty() {
                continue;
            }
            cur.push(&part);
            node = node.and_then(|n| n.children.get(&part).map(Arc::as_ref));
            if let Some(target) = node.and_then(Node::live_target) {
                hops += 1;
                if hops > MAX_SYMLINK_HOPS {
                    return norm;
                }
                changed = true;
                cur.pop();
                if target.is_absolute() {
                    cur.clear();
                }
                node = if cur.as_os_str().is_empty() {
                    Some(self.root.as_ref())
                } else {
                    self.get_node(&cur)
                };
                let mut prefix = Vec::new();
                push_components(target, &mut prefix);
                for item in prefix.into_iter().rev() {
                    queue.push_front(item);
                }
            }
        }
        if changed {
            Cow::Owned(cur)
        } else {
            norm
        }
    }
}
