// The server folders a queued transfer runs on: a worker opens each one without following a link, and the transfer uses that descriptor.
use super::parent::RemoteParent;
use super::walk::{walk_path, Walk};
use crate::backend::iomount::{self, mount_table};
use crate::backend::jobwork::Work;
use crate::backend::mountinfo::{MountRef, MountTable};
use crate::backend::opsreq::{destdir::{self, DestDir}, SourceReads};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

// Descriptors are few, so a job past either limit runs by name and keeps other writes waiting.
const MAX_PINS: usize = 64;
const MAX_HELD: usize = 256;
// The loop resolves at most this many folders of one job; a server folder after them stays unproven.
const MAX_LOOKED: usize = 1024;
const CANCEL_POLL: Duration = Duration::from_millis(25);

// Each held folder under the name the job gave it.
pub(crate) type View = HashMap<PathBuf, Arc<DestDir>>;

struct Pin {
    path: PathBuf,
    mount: u32,
    folder: Arc<DestDir>,
}

#[derive(Default)]
struct State {
    pins: HashMap<PathBuf, Pin>,
    looking: bool,
    // The transfer took its folders, or the job ended: a pin added now would be one no transfer uses.
    sealed: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Proof {
    shared: Arc<(Mutex<State>, Condvar)>,
    #[cfg(test)]
    fixture: bool,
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
    // The mount table alone says whether a job goes below a server's mount root, so a local job starts no thread.
    pub(crate) fn of(work: &Work, cancel: &Arc<AtomicBool>) -> Self {
        let proof = Self::default();
        // A merge opens folders inside its items by name again, and the other jobs hand names to programs.
        let Work::Transfer { paths, dest, policy, .. } = work else { return proof };
        if policy.is_merge() {
            return proof;
        }
        let Ok(table) = mount_table() else { return proof };
        let folders = server_folders(paths, dest, &table);
        if !folders.is_empty() {
            proof.look(folders, table, Arc::clone(cancel));
        }
        proof
    }

    // One waiting thread a job, gone at a cancel or the deadline; the reads themselves share their server's two readers.
    fn look(&self, folders: Vec<(PathBuf, PathBuf)>, table: Arc<MountTable>, cancel: Arc<AtomicBool>) {
        #[cfg(test)]
        super::round6_tests::look_started();
        self.state().looking = true;
        let looking = Looking(self.clone());
        let _ = std::thread::Builder::new().spawn(move || {
            let proof = &looking.0;
            let until = Instant::now() + iomount::CALL_DEADLINE;
            let stop = || cancel.load(Ordering::Relaxed) || proof.state().sealed || Instant::now() >= until;
            let mut reads = SourceReads::new(Arc::clone(&table));
            for (shown, path) in folders {
                if stop() {
                    break;
                }
                if let Some(pin) = open_pin(&shown, path, &table, &mut reads, &stop) {
                    proof.publish(shown, pin);
                }
            }
        });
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

    // The folders the transfer must use from here on; none is added once it has them.
    pub(crate) fn view(&self, cancel: &AtomicBool) -> View {
        let mut state = self.state();
        while state.looking && !cancel.load(Ordering::Relaxed) {
            state = self.shared.1.wait_timeout(state, CANCEL_POLL).unwrap_or_else(PoisonError::into_inner).0;
        }
        state.sealed = true;
        state.pins.iter().map(|(shown, pin)| (shown.clone(), Arc::clone(&pin.folder))).collect()
    }

    // Lets the folders go once no transfer will use them, so their drive can be ejected.
    pub(crate) fn close(&self) {
        let mut state = self.state();
        state.sealed = true;
        let pins = std::mem::take(&mut state.pins);
        drop(state);
        drop(pins);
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
        state.pins.len()
    }

    // Stands for a finished proof under a mount table that exists only in the test.
    #[cfg(test)]
    pub(super) fn fixture() -> Self {
        Self { fixture: true, ..Self::default() }
    }
}

// Every folder of a transfer that resolves below a server's mount root, as named and as resolved.
fn server_folders(paths: &[String], dest: &Path, table: &MountTable) -> Vec<(PathBuf, PathBuf)> {
    if !table.mounts().any(MountRef::can_wedge) {
        return Vec::new();
    }
    let mut folders = vec![dest.to_path_buf()];
    let mut seen: HashSet<PathBuf> = folders.iter().cloned().collect();
    for path in paths {
        let path = flea::bytename::view(path);
        if let Some(parent) = path.parent()
            && !seen.contains(parent)
        {
            if folders.len() == MAX_LOOKED {
                break;
            }
            seen.insert(parent.to_path_buf());
            folders.push(parent.to_path_buf());
        }
    }
    let below_root = |folder: PathBuf| {
        let Ok(Walk::Remote { mut hops, .. }) = walk_path(&folder, table) else { return None };
        let path = hops.pop()?;
        let mount = table.scope_enclosing(&path)?;
        (mount.can_wedge() && !mount.scope_at_root(&path)).then_some((folder, path))
    };
    folders.into_iter().filter_map(below_root).take(MAX_PINS).collect()
}

fn open_pin(shown: &Path, path: PathBuf, table: &MountTable, reads: &mut SourceReads, stop: &dyn Fn() -> bool) -> Option<Pin> {
    let parent = RemoteParent::checked(&path, table).ok()?;
    let (server, mount) = parent.mount();
    if iomount::is_stuck(&server, iomount::STUCK_TTL) {
        return None;
    }
    let name = shown.to_path_buf();
    let folder = reads.queued(&path, server, "transfer", Some(stop), move || parent.hold(&name)).ok()?.ok()?;
    Some(Pin { path, mount, folder: Arc::new(folder) })
}
