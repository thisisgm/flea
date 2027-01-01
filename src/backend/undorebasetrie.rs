// Compact copy-on-write component-edge trie shared by DiskLinks, SymlinkView, and lock-free Capture.
use std::ffi::OsStr;
#[cfg(test)]
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

#[path = "undorebasetrie_map.rs"]
mod map;
#[path = "undorebasetrie_ops.rs"]
mod ops;
#[cfg(test)]
use map::MapNode;
use map::PersistentMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Origin {
    #[default]
    Inherit,
    Disk(Arc<PathBuf>),
    Created,
    Absent,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum LinkState {
    #[default]
    Unset,
    Live(PathBuf),
    NotLink,
}

#[derive(Clone, Default)]
struct Node {
    origin: Origin,
    link: LinkState,
    // Total live symlinks at this node or any descendant.
    live_links: usize,
    // Number of direct children whose link state is Live.
    direct_links: usize,
    children: PersistentMap<Arc<Node>>,
}

impl Node {
    fn is_live(&self) -> bool {
        matches!(self.link, LinkState::Live(_))
    }

    fn live_target(&self) -> Option<&Path> {
        match &self.link {
            LinkState::Live(target) => Some(target.as_path()),
            _ => None,
        }
    }

    fn is_empty(&self) -> bool {
        self.origin == Origin::Inherit && self.link == LinkState::Unset && self.children.is_empty()
    }

    fn live(target: PathBuf, mark_created: bool) -> Arc<Self> {
        Arc::new(Self {
            origin: if mark_created {
                Origin::Created
            } else {
                Origin::Inherit
            },
            link: LinkState::Live(target),
            live_links: 1,
            direct_links: 0,
            children: PersistentMap::default(),
        })
    }

    fn nonlink(origin: Origin) -> Arc<Self> {
        Arc::new(Self {
            origin,
            link: LinkState::NotLink,
            live_links: 0,
            direct_links: 0,
            children: PersistentMap::default(),
        })
    }
}

#[cfg(test)]
fn collect_map_stats(
    map: &PersistentMap<Arc<Node>>,
    seen_nodes: &mut std::collections::HashSet<*const Node>,
    seen_maps: &mut std::collections::HashSet<*const MapNode<Arc<Node>>>,
    seen_keys: &mut std::collections::HashSet<*const OsString>,
    seen_paths: &mut std::collections::HashSet<*const PathBuf>,
) -> (usize, usize, usize) {
    use std::os::unix::ffi::OsStrExt;
    let Some(arc) = map.root_arc() else {
        return (0, 0, 0);
    };
    if !seen_maps.insert(Arc::as_ptr(arc)) {
        return (0, 0, 0);
    }
    let key_bytes = if seen_keys.insert(Arc::as_ptr(&arc.key)) {
        arc.key.as_bytes().len()
    } else {
        0
    };
    let (ln, lm, lb) = collect_map_stats(&arc.left, seen_nodes, seen_maps, seen_keys, seen_paths);
    let (rn, rm, rb) = collect_map_stats(&arc.right, seen_nodes, seen_maps, seen_keys, seen_paths);
    let (vn, vm, vb) = collect_node_stats(&arc.val, seen_nodes, seen_maps, seen_keys, seen_paths);
    (ln + rn + vn, 1 + lm + rm + vm, key_bytes + lb + rb + vb)
}

#[cfg(test)]
fn collect_node_stats(
    arc: &Arc<Node>,
    seen_nodes: &mut std::collections::HashSet<*const Node>,
    seen_maps: &mut std::collections::HashSet<*const MapNode<Arc<Node>>>,
    seen_keys: &mut std::collections::HashSet<*const OsString>,
    seen_paths: &mut std::collections::HashSet<*const PathBuf>,
) -> (usize, usize, usize) {
    use std::os::unix::ffi::OsStrExt;
    if !seen_nodes.insert(Arc::as_ptr(arc)) {
        return (0, 0, 0);
    }
    let own_bytes = match &arc.origin {
        Origin::Disk(p) if seen_paths.insert(Arc::as_ptr(p)) => p.as_os_str().as_bytes().len(),
        _ => 0,
    } + match &arc.link {
        LinkState::Live(p) => p.as_os_str().as_bytes().len(),
        _ => 0,
    };
    let (cn, cm, cb) =
        collect_map_stats(&arc.children, seen_nodes, seen_maps, seen_keys, seen_paths);
    (1 + cn, cm, own_bytes + cb)
}

fn note_link_visit(node: Option<&Arc<Node>>) {
    #[cfg(test)]
    if node.is_some_and(|n| n.live_links > 0) {
        crate::backend::undoprobe::link_index_visit();
    }
    #[cfg(not(test))]
    let _ = node;
}

pub(super) fn has_parent_dir(path: &Path) -> bool {
    path.components()
        .any(|comp| matches!(comp, Component::ParentDir))
}

fn path_components(path: &Path) -> Vec<&OsStr> {
    let mut out = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(s) => out.push(s),
            Component::ParentDir => {
                out.pop();
            }
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    out
}

fn detach(arc: &mut Arc<Node>, comps: &[&OsStr], count_origin: bool) -> Option<Arc<Node>> {
    let (&first, rest) = comps.split_first()?;
    #[cfg(test)]
    if count_origin {
        crate::backend::undoprobe::origin_index_visit();
    }
    #[cfg(not(test))]
    let _ = count_origin;
    if !arc.children.contains_key(first) {
        return None;
    }
    if rest.is_empty() {
        let node = Arc::make_mut(arc);
        let removed = node.children.remove(first)?;
        node.live_links -= removed.live_links;
        if removed.is_live() {
            node.direct_links -= 1;
        }
        return Some(removed);
    }
    let mut child = Arc::clone(arc.children.get(first)?);
    let removed = detach(&mut child, rest, count_origin)?;
    let node = Arc::make_mut(arc);
    node.live_links -= removed.live_links;
    if child.is_empty() {
        node.children.remove(first);
    } else {
        node.children.insert(first, child);
    }
    Some(removed)
}

fn attach(
    arc: &mut Arc<Node>,
    comps: &[&OsStr],
    replacement: Arc<Node>,
    count_origin: bool,
) -> isize {
    let Some((&first, rest)) = comps.split_first() else {
        return 0;
    };
    #[cfg(test)]
    if count_origin {
        crate::backend::undoprobe::origin_index_visit();
    }
    #[cfg(not(test))]
    let _ = count_origin;
    if rest.is_empty() {
        if replacement.is_empty() {
            if !arc.children.contains_key(first) {
                return 0;
            }
            let node = Arc::make_mut(arc);
            if let Some(old) = node.children.remove(first) {
                node.live_links -= old.live_links;
                if old.is_live() {
                    node.direct_links -= 1;
                }
                return -(old.live_links as isize);
            }
            return 0;
        }
        let new_live = replacement.live_links;
        let new_is_live = replacement.is_live();
        let node = Arc::make_mut(arc);
        let old = node.children.insert(first, replacement);
        let old_live = old.as_ref().map_or(0, |n| n.live_links);
        let old_is_live = old.as_ref().is_some_and(|n| n.is_live());
        node.live_links = node.live_links + new_live - old_live;
        node.direct_links = node.direct_links + usize::from(new_is_live) - usize::from(old_is_live);
        return (new_live as isize) - (old_live as isize);
    }
    if replacement.is_empty() && !arc.children.contains_key(first) {
        return 0;
    }
    let mut child = arc.children.get(first).map(Arc::clone).unwrap_or_default();
    let delta = attach(&mut child, rest, replacement, count_origin);
    let node = Arc::make_mut(arc);
    node.live_links = (node.live_links as isize + delta) as usize;
    if child.is_empty() {
        node.children.remove(first);
    } else {
        node.children.insert(first, child);
    }
    delta
}

#[derive(Clone, Default)]
pub(super) struct PathTrie {
    root: Arc<Node>,
}

impl PathTrie {
    pub(super) fn has_links(&self) -> bool {
        self.root.live_links > 0
    }
    #[cfg(test)]
    pub(super) fn live_links(&self) -> usize {
        self.root.live_links
    }
    #[cfg(test)]
    pub(super) fn unique_backing_stats(&self) -> (usize, usize, usize) {
        let mut seen_nodes = std::collections::HashSet::new();
        let mut seen_maps = std::collections::HashSet::new();
        let mut seen_keys = std::collections::HashSet::new();
        let mut seen_paths = std::collections::HashSet::new();
        collect_node_stats(
            &self.root,
            &mut seen_nodes,
            &mut seen_maps,
            &mut seen_keys,
            &mut seen_paths,
        )
    }
    #[cfg(test)]
    pub(super) fn unique_backing_stats_with(&self, other: &Self) -> (usize, usize, usize) {
        let mut seen_nodes = std::collections::HashSet::new();
        let mut seen_maps = std::collections::HashSet::new();
        let mut seen_keys = std::collections::HashSet::new();
        let mut seen_paths = std::collections::HashSet::new();
        let (n1, m1, b1) = collect_node_stats(
            &self.root,
            &mut seen_nodes,
            &mut seen_maps,
            &mut seen_keys,
            &mut seen_paths,
        );
        let (n2, m2, b2) = collect_node_stats(
            &other.root,
            &mut seen_nodes,
            &mut seen_maps,
            &mut seen_keys,
            &mut seen_paths,
        );
        (n1 + n2, m1 + m2, b1 + b2)
    }
    #[cfg(test)]
    pub(super) fn node_count(&self) -> usize {
        self.unique_backing_stats().0
    }

    fn get_arc_comps(&self, comps: &[&OsStr]) -> Option<&Arc<Node>> {
        let mut cur = &self.root;
        for comp in comps {
            cur = cur.children.get(comp)?;
        }
        Some(cur)
    }

    fn get_node(&self, path: &Path) -> Option<&Node> {
        self.get_arc_comps(&path_components(path)).map(Arc::as_ref)
    }

    pub(super) fn has_links_in_dir(&self, dir: &Path) -> bool {
        self.has_links() && self.get_node(dir).is_some_and(|n| n.direct_links > 0)
    }

    pub(super) fn lookup(&self, path: &Path) -> Option<&Path> {
        if !self.has_links() {
            return None;
        }
        self.get_node(path).and_then(Node::live_target)
    }

    pub(super) fn lookup_parts(&self, dir: &Path, name: &OsStr) -> Option<&Path> {
        if !self.has_links() {
            return None;
        }
        self.get_node(dir)
            .filter(|n| n.direct_links > 0)
            .and_then(|n| n.children.get(name))
            .and_then(|n| n.live_target())
    }

    pub(super) fn step_info(&self, path: &Path) -> (Origin, LinkState) {
        match self.get_node(path) {
            Some(node) => (node.origin.clone(), node.link.clone()),
            None => (Origin::Inherit, LinkState::Unset),
        }
    }

    fn effective_origin_comps(&self, comps: &[&OsStr]) -> Option<PathBuf> {
        let mut disk = Some(PathBuf::from("/"));
        let mut cur: Option<&Node> = Some(&self.root);
        for comp in comps {
            cur = cur.and_then(|n| n.children.get(comp).map(Arc::as_ref));
            match cur.map(|n| &n.origin) {
                Some(Origin::Disk(base)) => disk = Some((**base).clone()),
                Some(Origin::Created | Origin::Absent) => disk = None,
                Some(Origin::Inherit) | None => {
                    if let Some(d) = &mut disk {
                        d.push(comp);
                    } else if cur.is_none() {
                        return None;
                    }
                }
            }
        }
        disk
    }

    pub(super) fn effective_origin(&self, path: &Path) -> Option<PathBuf> {
        self.effective_origin_comps(&path_components(path))
    }
}
