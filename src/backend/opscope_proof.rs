// The server folders a job runs on: a worker opens each one without following a link, and the job uses or checks that descriptor.
use super::parent::RemoteParent;
use super::walk::{look, walk_path, FileId, Walk};
use super::Stand;
use crate::backend::iomount::{self, mount_table};
use crate::backend::jobwork::Work;
use crate::backend::mountinfo::{has_trailing_follow, MountRef, MountTable};
use crate::backend::opsreq::{destdir::{self, DestDir}, SourceReads};
use std::collections::{HashMap, HashSet};
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

// Descriptors are few, so a job past either limit runs unproven and keeps other writes waiting.
const MAX_PINS: usize = 64;
const MAX_HELD: usize = 256;
// The worker resolves at most this many folders and items of one job; a server path after them stays unproven.
const MAX_LOOKED: usize = 1024;
const CANCEL_POLL: Duration = Duration::from_millis(25);
pub(crate) const MOVED: &str = "a folder on the server changed, so nothing more was done there";
const SWAPPED: &str = "an item or folder of this action changed while another job runs, so nothing was done";
const UNPROVEN: &str = "a folder on the server could not be checked while another job runs, so nothing was done";

// Each held folder under the name the job gave it.
pub(crate) type View = HashMap<PathBuf, Arc<DestDir>>;

struct Pin {
    path: PathBuf,
    mount: u32,
    server: PathBuf,
    // Gone once the job is done with it; where the job worked is still known until its row goes.
    folder: Option<Arc<DestDir>>,
}

// An action's item on a server that is no link, so the action opens nothing outside the item's own folder.
#[derive(Clone)]
struct Plain {
    id: FileId,
    server: PathBuf,
}

#[derive(Default)]
struct State {
    table: Option<Arc<MountTable>>,
    pins: HashMap<PathBuf, Pin>,
    plain: HashMap<PathBuf, Plain>,
    // Where a write beside a job was compared with it.
    stand: Option<Arc<Stand>>,
    looking: bool,
    // The job took its folders, or it ended: a pin added now would be one no job uses.
    sealed: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Proof {
    shared: Arc<(Mutex<State>, Condvar)>,
    #[cfg(test)]
    fixture: bool,
}

// What a job names, as it spells it. The request loop reads no file for this; the worker finds out which are on a server.
#[derive(Default)]
struct Named {
    folders: Vec<PathBuf>,
    seen: HashSet<PathBuf>,
    items: Vec<PathBuf>,
}

impl Named {
    fn folder(&mut self, folder: &Path) {
        if self.folders.len() < MAX_LOOKED && !self.seen.contains(folder) {
            self.seen.insert(folder.to_path_buf());
            self.folders.push(folder.to_path_buf());
        }
    }

    // A source's own folder, and the source itself where a closing "/" or "/." makes the job open it as a folder.
    fn source(&mut self, source: &Path) {
        if let Some(parent) = source.parent() {
            self.folder(parent);
        }
        if has_trailing_follow(source) {
            self.folder(source);
        }
    }

    fn of(work: &Work) -> Self {
        let mut named = Self::default();
        let selection = match work {
            Work::Transfer { dest, destination, selection, .. } => {
                named.folder(dest);
                destination.iter().for_each(|shown| named.folder(&shown.path));
                selection
            }
            Work::Archive { compressing, archive, dest, selection, .. } => {
                dest.parent().into_iter().for_each(|parent| named.folder(parent));
                if !compressing {
                    named.source(archive);
                }
                selection
            }
            Work::Rclone(send) => &send.selection,
            Work::Action { selection, .. } | Work::Send { selection, .. } => selection,
        };
        let action = matches!(work, Work::Action { .. });
        let mut source = |path: &Path| {
            named.source(path);
            if action && named.items.len() < MAX_LOOKED {
                named.items.push(path.to_path_buf());
            }
        };
        let paths = match work {
            Work::Rclone(send) => &send.paths,
            Work::Transfer { paths, .. } | Work::Archive { paths, .. } | Work::Action { paths, .. } | Work::Send { paths, .. } => paths,
        };
        paths.iter().filter(|path| !path.is_empty()).for_each(|path| source(&flea::bytename::view(path)));
        selection.iter().flatten().for_each(|item| source(&item.path));
        named
    }
}

// Ends the look however its thread ends, so a transfer never waits for one that is gone.
struct Looking(Proof);

impl Drop for Looking {
    fn drop(&mut self) {
        self.0.state().looking = false;
        self.0.shared.1.notify_all();
    }
}

impl Proof {
    pub(crate) fn of(work: &Work, cancel: &Arc<AtomicBool>) -> Self {
        Self::look(Named::of(work), Arc::clone(cancel))
    }

    // The same for an operation that runs outside the queue.
    pub(super) fn over(targets: &[PathBuf], sources: &[PathBuf]) -> Self {
        let mut named = Named::default();
        targets.iter().for_each(|target| named.folder(target));
        sources.iter().for_each(|source| named.source(source));
        Self::look(named, Default::default())
    }

    // One waiting thread a job, gone at a cancel or the deadline; the reads themselves share their server's two readers.
    fn look(named: Named, cancel: Arc<AtomicBool>) -> Self {
        let proof = Self::default();
        let Ok(table) = mount_table() else { return proof };
        // No server is mounted, so no name of the job leads to one.
        if named.folders.is_empty() || !table.mounts().any(MountRef::can_wedge) {
            return proof;
        }
        #[cfg(test)]
        if named.folders.iter().any(|folder| table.scope_enclosing(folder).is_some_and(|m| m.can_wedge() && !m.scope_at_root(folder))) {
            super::round6_tests::look_started();
        }
        let mut state = proof.state();
        (state.looking, state.table) = (true, Some(Arc::clone(&table)));
        drop(state);
        let looking = Looking(proof.clone());
        let _ = std::thread::Builder::new().spawn(move || {
            let proof = &looking.0;
            let until = Instant::now() + iomount::CALL_DEADLINE;
            let stop = || cancel.load(Ordering::Relaxed) || proof.state().sealed || Instant::now() >= until;
            let mut reads = SourceReads::new(Arc::clone(&table));
            let mut tried = 0;
            for shown in named.folders {
                if stop() {
                    return;
                }
                let Some((path, false)) = on_server(&shown, &table) else { continue };
                if let Some(pin) = open_pin(&shown, path, &table, &mut reads, &stop) {
                    proof.publish(shown, pin);
                }
                tried += 1;
                if tried == MAX_PINS {
                    break;
                }
            }
            for item in named.items {
                if stop() {
                    return;
                }
                if let Some(plain) = proof.look_at_item(&item, &table, &mut reads, &stop) {
                    proof.state().plain.insert(item, plain);
                }
            }
        });
        proof
    }

    // Reads the item in its held folder, or by its resolved name at a mount root, which nothing can swap.
    fn look_at_item(&self, item: &Path, table: &MountTable, reads: &mut SourceReads, stop: &dyn Fn() -> bool) -> Option<Plain> {
        let (parent, leaf) = (item.parent()?, item.file_name()?);
        let (path, at_root) = on_server(parent, table)?;
        let held = self.state().pins.get(parent).and_then(|pin| pin.folder.clone());
        let at = if at_root { path.join(leaf) } else { held.as_ref()?.at().join(leaf) };
        let (server, _) = RemoteParent::checked(&path, table).ok()?.mount();
        let read = move || at.symlink_metadata().ok().filter(|meta| !meta.is_symlink());
        let meta = reads.queued(&path, server.clone(), "action", (Some(stop), Duration::MAX), read).ok()??;
        Some(Plain { id: (meta.dev(), meta.ino()), server })
    }

    pub(crate) fn standing(self, stand: Option<Stand>) -> Self {
        self.state().stand = stand.map(Arc::new);
        self
    }

    // Whether a write beside a job still uses what was compared with that job. Reads local names alone.
    pub(crate) fn stands(&self) -> Result<(), String> {
        let state = self.state();
        let Some(stand) = state.stand.clone() else { return Ok(()) };
        let held = stand.servers.iter().all(|(shown, path)| state.pins.get(shown).is_some_and(|pin| pin.path == *path));
        drop(state);
        if !held {
            return Err(UNPROVEN.to_string());
        }
        let same = |(folder, id): &(PathBuf, FileId)| folder.metadata().is_ok_and(|meta| (meta.dev(), meta.ino()) == *id);
        // An item that is gone meets no job, and the write says so itself.
        let kept = |(item, was): (&PathBuf, &Option<FileId>)| {
            look(item, true).is_ok_and(|now| now.is_none_or(|meta| Some((meta.dev(), meta.ino())) == *was))
        };
        if stand.folders.iter().all(same) && stand.items.iter().all(kept) { Ok(()) } else { Err(SWAPPED.to_string()) }
    }

    // Whether an item opened for a change is still the one compared with the job, or the one in its held server folder.
    pub(crate) fn admitted(&self, item: &Path, meta: &Metadata) -> bool {
        let state = self.state();
        let Some(stand) = state.stand.clone() else { return true };
        let held = item.parent().and_then(|parent| state.pins.get(parent)?.folder.clone());
        drop(state);
        let id = Some((meta.dev(), meta.ino()));
        match (stand.items.get(item), held, item.file_name()) {
            (Some(was), ..) => *was == id && (meta.is_dir() || meta.nlink() == 1),
            (None, Some(folder), Some(leaf)) => look(&folder.at().join(leaf), false).is_ok_and(|now| now.map(|now| (now.dev(), now.ino())) == id),
            // Nothing can swap a mount root.
            _ => true,
        }
    }

    // The folder new names go into beside a job, held open as the one that was compared; None without a job.
    pub(crate) fn folder(&self, at: &Path) -> Result<Option<Arc<DestDir>>, String> {
        let state = self.state();
        let Some(stand) = state.stand.clone() else { return Ok(None) };
        let (table, held) = (state.table.clone(), state.pins.get(at).and_then(|pin| pin.folder.clone()));
        drop(state);
        if held.is_some() {
            return Ok(held);
        }
        let opened = match stand.folders.iter().find(|(shown, _)| shown == at) {
            Some((_, id)) => DestDir::recorded(at).ok().filter(|folder| folder.has_id(*id)),
            None => table.and_then(|table| RemoteParent::checked(at, &table).ok()?.hold(at).ok()),
        };
        opened.map(|folder| Some(Arc::new(folder.proved()))).ok_or_else(|| SWAPPED.to_string())
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.shared.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, shown: PathBuf, pin: Pin) {
        let mut state = self.state();
        if !state.sealed && destdir::open_folders() <= MAX_HELD {
            state.pins.insert(shown, pin);
        }
    }

    // The folders the job must use from here on; none is added once it has them.
    pub(crate) fn view(&self, cancel: &AtomicBool) -> View {
        let mut state = self.state();
        while state.looking && !cancel.load(Ordering::Relaxed) {
            state = self.shared.1.wait_timeout(state, CANCEL_POLL).unwrap_or_else(PoisonError::into_inner).0;
        }
        state.sealed = true;
        let view: View = state.pins.iter().filter_map(|(shown, pin)| Some((shown.clone(), pin.folder.clone()?))).collect();
        drop(state);
        #[cfg(test)]
        view.keys().for_each(|shown| destdir::test_hook::passed(shown));
        view
    }

    // Lets the folders go once no job will use them, so their drive can be ejected.
    pub(crate) fn close(&self) {
        let mut state = self.state();
        state.sealed = true;
        let folders: Vec<_> = state.pins.values_mut().filter_map(|pin| pin.folder.take()).collect();
        drop(state);
        drop(folders);
    }

    // Whether each name still leads to the folder held for it, asked right before a job that works by name uses one.
    // A step that uses one item asks about that item and its folder alone: the job itself may have changed the others.
    pub(crate) fn steady(&self, only: Option<&Path>, cancel: &AtomicBool) -> Result<(), String> {
        if only.is_none() {
            self.stands()?;
        }
        let state = self.state();
        let Some(table) = state.table.clone() else { return Ok(()) };
        let folder = |(shown, pin): (&PathBuf, &Pin)| Some((shown.clone(), pin.server.clone(), pin.folder.clone()?));
        let item = |(item, plain): (&PathBuf, &Plain)| (item.clone(), plain.clone());
        let (folders, items): (Vec<_>, Vec<_>) = match only {
            Some(one) => (
                one.parent().into_iter().chain([one]).filter_map(|at| state.pins.get_key_value(at)).filter_map(folder).collect(),
                state.plain.get_key_value(one).into_iter().map(item).collect(),
            ),
            None => (state.pins.iter().filter_map(folder).collect(), state.plain.iter().map(item).collect()),
        };
        drop(state);
        let mut reads = SourceReads::new(table);
        let stop = || cancel.load(Ordering::Relaxed);
        let mut ask = |path: &Path, server: PathBuf, look: Box<dyn FnOnce() -> bool + Send>| {
            #[cfg(test)]
            super::round8_tests::recheck();
            let until: (Option<&dyn Fn() -> bool>, _) = (Some(&stop), iomount::CALL_DEADLINE);
            let same = reads.queued(path, server, "transfer", until, look).map_err(|error| error.msg)?;
            if same { Ok(()) } else { Err(MOVED.to_string()) }
        };
        for (shown, server, folder) in folders {
            ask(&shown, server, Box::new(move || folder.leads()))?;
        }
        for (item, Plain { id, server }) in items {
            let at = item.clone();
            ask(&item, server, Box::new(move || {
                at.symlink_metadata().is_ok_and(|meta| !meta.is_symlink() && (meta.dev(), meta.ino()) == id)
            }))?;
        }
        Ok(())
    }

    // Whether a source spelled as a folder lies on a server with no folder held for it, so a link there would be followed.
    pub(crate) fn unopened(&self, view: &View, source: &Path) -> bool {
        if !has_trailing_follow(source) || view.contains_key(source) {
            return false;
        }
        let Some(table) = self.state().table.clone() else { return false };
        // Nothing can swap a mount root; a walk that cannot tell where the name leads proves nothing.
        !matches!(walk_path(source, &table), Ok(Walk::Local { .. })) && !on_server(source, &table).is_some_and(|(_, at_root)| at_root)
    }

    // Whether an action's item on a server was seen to be no link.
    pub(super) fn is_plain(&self, item: &Path) -> bool {
        #[cfg(test)]
        if self.fixture {
            return !item.is_symlink();
        }
        self.state().plain.contains_key(item)
    }

    pub(super) fn holds(&self, dir: &Path, path: &Path, mount: MountRef<'_>) -> bool {
        #[cfg(test)]
        if self.fixture {
            return !path.ancestors().take_while(|at| *at != mount.mount()).any(Path::is_symlink);
        }
        match self.state().pins.get(dir) {
            Some(pin) => pin.path == path && pin.mount == mount.scope_id(),
            None => mount.scope_at_root(path),
        }
    }

    pub(super) fn has_pin(&self, dir: &Path) -> bool {
        self.state().pins.contains_key(dir)
    }

    // How many folders the finished look holds.
    #[cfg(test)]
    pub(crate) fn wait_until_held(&self) -> usize {
        let state = self.shared.1.wait_while(self.state(), |state| state.looking).unwrap();
        state.pins.values().filter(|pin| pin.folder.is_some()).count()
    }

    // Stands for a finished proof under a mount table that exists only in the test.
    #[cfg(test)]
    pub(super) fn fixture() -> Self {
        Self { fixture: true, ..Self::default() }
    }
}

// The path a folder's name leads to on a server and whether it is the mount root; a local folder answers None.
fn on_server(folder: &Path, table: &MountTable) -> Option<(PathBuf, bool)> {
    let Ok(Walk::Remote { mut hops, .. }) = walk_path(folder, table) else { return None };
    let path = hops.pop()?;
    let mount = table.scope_enclosing(&path).filter(|mount| mount.can_wedge())?;
    let at_root = mount.scope_at_root(&path);
    Some((path, at_root))
}

fn open_pin(shown: &Path, path: PathBuf, table: &MountTable, reads: &mut SourceReads, stop: &dyn Fn() -> bool) -> Option<Pin> {
    let parent = RemoteParent::checked(&path, table).ok()?;
    let (server, mount) = parent.mount();
    if iomount::is_stuck(&server, iomount::STUCK_TTL) {
        return None;
    }
    let name = shown.to_path_buf();
    let folder = reads.queued(&path, server.clone(), "transfer", (Some(stop), Duration::MAX), move || parent.hold(&name)).ok()?.ok()?;
    Some(Pin { path, mount, server, folder: Some(Arc::new(folder.proved())) })
}
