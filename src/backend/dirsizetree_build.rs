// Records watched folders during a walk and assembles a compact Tree for incremental refresh.
use super::scan::{sub_mounts, SubMount};
use super::{push_name, Node, Tree, NONE};
use crate::backend::dirsize::{stat, DirSize, Pin};
use crate::backend::dirsizewatch::{Pins, TreeWatch};
use foldhash::{HashMap, HashMapExt};
use std::ffi::{c_int, CStr};
use std::fs::File;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use std::time::Instant;

struct RawDir {
    wd: c_int,
    self_bytes: u64,
    files_bytes: u64,
    children: Vec<(u32, u16, u64)>,
    finished: bool,
}

struct BuildState {
    whole: bool,
    has_links: bool,
    root: Option<stat::Identity>,
    wds: Vec<c_int>,
    dirs: HashMap<u64, RawDir>,
    child_names: Vec<u8>,
}

pub(crate) struct Builder {
    watch: TreeWatch,
    start_gen: u64,
    walked_at: Instant,
    whole: AtomicBool,
    recording: AtomicBool,
    state: Mutex<BuildState>,
}

impl Builder {
    pub(crate) fn new(watch: TreeWatch) -> Self {
        let start_gen = watch.generation();
        Self {
            watch,
            start_gen,
            walked_at: Instant::now(),
            whole: AtomicBool::new(true),
            recording: AtomicBool::new(true),
            state: Mutex::new(BuildState {
                whole: true,
                has_links: false,
                root: None,
                wds: Vec::new(),
                dirs: HashMap::new(),
                child_names: Vec::new(),
            }),
        }
    }

    pub(crate) fn finish(
        self,
        path: &Path,
        mounts: &str,
        size: DirSize,
        linked_outside: bool,
    ) -> Pins {
        let state = self.state.into_inner().unwrap_or_else(|p| p.into_inner());
        let root_pair = state.root.map(|(dev, ino, _)| (dev, ino));
        let whole = state.whole && !linked_outside;
        if !whole || size.partial || state.has_links {
            return Pins::from_wds(self.watch, state.wds, whole, root_pair);
        }
        let Some(root) = state.root else {
            return Pins::from_wds(self.watch, state.wds, false, None);
        };
        let wds = state.wds;
        // Only resolve sub-mounts after the walk proved the root is local and watchable.
        let under = sub_mounts(path, mounts);
        match assemble(
            root,
            state.dirs,
            &state.child_names,
            (wds.len(), size.bytes),
            (self.start_gen, self.walked_at),
            under,
        ) {
            Some(tree) => Pins::from_tree(self.watch, root_pair, tree),
            None => Pins::from_wds(self.watch, wds, true, root_pair),
        }
    }
}

impl Pin for Builder {
    fn recording(&self) -> bool {
        self.recording.load(Ordering::Relaxed)
    }

    fn enter(&self, dir: &File, identity: stat::Identity) {
        if !self.whole.load(Ordering::Relaxed) {
            return;
        }
        let wd = self.watch.arm_fd(dir);
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if !state.whole {
            drop(state);
            if let Some(wd) = wd {
                self.watch.retire_one(wd);
            }
            return;
        }
        let Some(wd) = wd else {
            state.whole = false;
            self.whole.store(false, Ordering::Relaxed);
            self.recording.store(false, Ordering::Relaxed);
            return;
        };
        state.wds.push(wd);
        if state.root.is_none() {
            state.root = Some(identity);
        }
        if !state.has_links {
            use std::collections::hash_map::Entry;
            match state.dirs.entry(identity.1) {
                Entry::Occupied(_) => {
                    state.has_links = true;
                    self.recording.store(false, Ordering::Relaxed);
                    state.dirs.clear();
                    state.child_names.clear();
                }
                Entry::Vacant(slot) => {
                    slot.insert(RawDir {
                        wd,
                        self_bytes: 0,
                        files_bytes: 0,
                        children: Vec::new(),
                        finished: false,
                    });
                }
            }
        }
    }

    fn leave(
        &self,
        identity: stat::Identity,
        self_bytes: u64,
        files_bytes: u64,
        children: &[(&CStr, u64)],
    ) {
        if !self.recording.load(Ordering::Relaxed) {
            return;
        }
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if !state.whole || state.has_links {
            return;
        }
        if !state.dirs.contains_key(&identity.1) {
            return;
        }
        let mut packed = Vec::with_capacity(children.len());
        for &(name, ino) in children {
            let Some((start, len)) = push_name(&mut state.child_names, name.to_bytes_with_nul())
            else {
                state.has_links = true;
                self.recording.store(false, Ordering::Relaxed);
                state.dirs.clear();
                state.child_names.clear();
                return;
            };
            packed.push((start, len, ino));
        }
        if let Some(dir) = state.dirs.get_mut(&identity.1) {
            dir.self_bytes = self_bytes;
            dir.files_bytes = files_bytes;
            dir.children = packed;
            dir.finished = true;
        }
    }

    fn saw_link(&self) {
        self.recording.store(false, Ordering::Relaxed);
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if !state.has_links {
            state.has_links = true;
            state.dirs.clear();
            state.child_names.clear();
        }
    }
}

fn assemble(
    root: stat::Identity,
    mut dirs: HashMap<u64, RawDir>,
    child_names: &[u8],
    (expected_wds, expected_bytes): (usize, u64),
    (start_gen, walked_at): (u64, Instant),
    sub_mounts: Vec<SubMount>,
) -> Option<Tree> {
    let expected_nodes = dirs.len();
    if expected_nodes == 0 || expected_nodes != expected_wds {
        return None;
    }
    let mut nodes: Vec<Node> = Vec::with_capacity(expected_nodes);
    let mut names = Vec::with_capacity(child_names.len());
    let mut total_bytes = 0u64;
    let mut stack: Vec<(u32, u32, u16, u64)> = vec![(NONE, 0, 0, root.1)];
    while let Some((parent, src_start, src_len, ino)) = stack.pop() {
        let raw = dirs.remove(&ino)?;
        if !raw.finished {
            return None;
        }
        let idx = u32::try_from(nodes.len()).ok()?;
        if idx == NONE {
            return None;
        }
        let name_slice = &child_names[src_start as usize..src_start as usize + src_len as usize];
        let (name_start, name_len) = push_name(&mut names, name_slice)?;
        let next_sibling = if parent == NONE {
            NONE
        } else {
            let prev = nodes[parent as usize].first_child;
            nodes[parent as usize].first_child = idx;
            prev
        };
        nodes.push(Node {
            ino,
            self_bytes: raw.self_bytes,
            files_bytes: raw.files_bytes,
            wd: raw.wd,
            parent,
            first_child: NONE,
            next_sibling,
            name_start,
            name_len,
            alive: true,
        });
        total_bytes = total_bytes
            .checked_add(raw.self_bytes)?
            .checked_add(raw.files_bytes)?;
        for (cstart, clen, cino) in raw.children {
            stack.push((idx, cstart, clen, cino));
        }
    }
    if !dirs.is_empty() || nodes.len() != expected_nodes || total_bytes != expected_bytes {
        return None;
    }
    names.shrink_to_fit();
    Some(Tree {
        dev: root.0,
        mount: root.2,
        nodes,
        names,
        live: expected_nodes,
        total_bytes,
        checked_gen: start_gen,
        walked_at,
        sub_mounts,
    })
}
