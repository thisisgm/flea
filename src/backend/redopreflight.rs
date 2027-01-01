// Paths freed or populated by earlier steps of one redo, plus identity tracking and staged rollback.
use super::{error, Replay};
use crate::backend::bulkrename::TEMP_PREFIX;
use crate::backend::durable::Durability;
use crate::backend::renamecompat;
use crate::backend::undo::{ItemIdentity, Step};
use crate::error::FleaError;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(super) struct Preflight {
    pub(super) produced: HashSet<PathBuf>,
    vacated: HashMap<PathBuf, Option<(u64, u64)>>,
    vacated_inodes: HashMap<(u64, u64), Vec<PathBuf>>,
}

impl Preflight {
    pub(super) fn vacate(&mut self, path: &Path, identity: Option<&ItemIdentity>) {
        self.produced.remove(path);
        let dev_ino = identity.map(|id| {
            let (dev, ino, _) = id.parts();
            (dev, ino)
        });
        if let Some(Some(prev)) = self.vacated.insert(path.to_path_buf(), dev_ino) {
            self.remove_inode(prev, path);
        }
        if let Some(key) = dev_ino {
            self.vacated_inodes
                .entry(key)
                .or_default()
                .push(path.to_path_buf());
        }
    }

    pub(super) fn take_vacated(&mut self, path: &Path) -> bool {
        if let Some(dev_ino) = self.vacated.remove(path) {
            if let Some(key) = dev_ino {
                self.remove_inode(key, path);
            }
            return true;
        }
        false
    }

    pub(super) fn take_alias(&mut self, path: &Path, meta: &std::fs::Metadata) -> bool {
        use std::os::unix::fs::MetadataExt;
        let key = (meta.dev(), meta.ino());
        let Some(paths) = self.vacated_inodes.get_mut(&key) else {
            return false;
        };
        let Some(pos) = paths.iter().position(|gone| gone.parent() == path.parent()) else {
            return false;
        };
        let gone = paths.swap_remove(pos);
        if paths.is_empty() {
            self.vacated_inodes.remove(&key);
        }
        self.vacated.remove(&gone);
        true
    }

    fn remove_inode(&mut self, key: (u64, u64), path: &Path) {
        if let Some(paths) = self.vacated_inodes.get_mut(&key) {
            if let Some(pos) = paths.iter().position(|p| p == path) {
                paths.swap_remove(pos);
            }
            if paths.is_empty() {
                self.vacated_inodes.remove(&key);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn vacates(&self, path: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        self.vacated.contains_key(path)
            || path.symlink_metadata().ok().is_some_and(|meta| {
                self.vacated_inodes
                    .get(&(meta.dev(), meta.ino()))
                    .is_some_and(|paths| paths.iter().any(|gone| gone.parent() == path.parent()))
            })
    }
}

// Tracks per-inode identity transitions within one redo so hard-linked aliases follow earlier moves in O(1).
#[derive(Default)]
pub(super) struct MoveChain {
    by_item: HashMap<(u64, u64, u32), Vec<(ItemIdentity, ItemIdentity)>>,
}

impl MoveChain {
    pub(super) fn record(&mut self, old: &ItemIdentity, new: &ItemIdentity) {
        self.by_item
            .entry(old.parts())
            .or_default()
            .push((old.clone(), new.clone()));
    }

    pub(super) fn resolve(&self, identity: &ItemIdentity) -> ItemIdentity {
        let mut cur = identity.clone();
        if let Some(pairs) = self.by_item.get(&cur.parts()) {
            for (old, new) in pairs {
                if cur.unchanged_for_move(old) {
                    cur = new.clone();
                }
            }
        }
        cur
    }
}

impl Replay {
    // sshfs may number an untouched folder anew. Its record takes that number before the first step moves the folder's date.
    pub(super) fn renumber_folders(
        &mut self,
        mounts: &str,
        cancel: &AtomicBool,
    ) -> Result<(), FleaError> {
        let mut seen: HashMap<PathBuf, Option<ItemIdentity>> = HashMap::new();
        let mut device = (0, false);
        for (path, recorded) in self
            .steps
            .iter_mut()
            .filter_map(|saved| saved.parent.as_mut())
        {
            let dev = recorded.parts().0;
            if device.0 != dev {
                device = (dev, recorded.on_sshfs(mounts));
            }
            // A link in the folder place keeps its number, since an equal link can lead to another folder.
            if !device.1 || !recorded.is_dir() {
                continue;
            }
            if !seen.contains_key(path) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(error(Path::new(""), "redo cancelled"));
                }
                seen.insert(path.clone(), ItemIdentity::inspect_in(path, mounts).ok());
                #[cfg(test)]
                super::sshfs_tests::after_parent_probe();
            }
            if let Some(Some(now)) = seen.get(path)
                && now.is_dir()
                && !recorded.same_item(now)
                && recorded.renumbered(now, mounts)
            {
                *recorded = now.clone();
            }
        }
        Ok(())
    }
}

// Mutable execution state for one Replay::run pass.
#[derive(Default)]
pub(super) struct RunState {
    pub(super) steps: Vec<Step>,
    pub(super) live: HashMap<PathBuf, ItemIdentity>,
    pub(super) chain: MoveChain,
    pub(super) changes: Vec<(ItemIdentity, ItemIdentity)>,
    pub(super) recreated: Vec<(
        crate::backend::undorebase::CompactPath,
        ItemIdentity,
        ItemIdentity,
    )>,
    pub(super) hardlinks: Vec<(ItemIdentity, ItemIdentity)>,
    pub(super) recreated_dirs: crate::backend::undorebase::PathPool,
    pub(super) notes: Vec<String>,
    pub(super) records: crate::backend::copymanifest::Batch,
    // The last move's item was matched by what a drive repeats for another one, so no older step may follow it.
    pub(super) guessed: bool,
}

pub(super) fn is_bulk_temp(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(TEMP_PREFIX.as_bytes()))
}

fn is_staged(path: &Path, staged: &HashSet<PathBuf>) -> bool {
    staged.contains(path) || is_bulk_temp(path)
}

// The leaves still parked under staging names, sorted and joined for the message a person reads.
fn parked_staged(live: &HashMap<PathBuf, ItemIdentity>, staged: &HashSet<PathBuf>) -> String {
    let mut names: Vec<&OsStr> = live
        .keys()
        .filter(|path| is_staged(path, staged))
        .map(|path| path.file_name().unwrap_or_else(|| path.as_os_str()))
        .collect();
    names.sort_unstable();
    let shown: Vec<String> = names
        .iter()
        .map(|name| name.display().to_string())
        .collect();
    shown.join(", ")
}

// Reverts landed moves while any file remains parked under a staging name so cancel or failure never hides files silently.
pub(super) fn rollback_staged(state: &mut RunState, staged: &HashSet<PathBuf>, mounts: &str) {
    // Counted once and kept current below, so a long rollback never walks `live` again for each step.
    let mut parked = state
        .live
        .keys()
        .filter(|path| is_staged(path, staged))
        .count();
    if parked == 0 {
        return;
    }
    let mut dirs: HashSet<PathBuf> = HashSet::new();
    let mut rollback_err: Option<FleaError> = None;
    while parked > 0 {
        let Some(Step::Moved {
            from, to, after, ..
        }) = state.steps.last()
        else {
            break;
        };
        let (from, to, expected) = (from.clone(), to.clone(), state.chain.resolve(after));
        let current = match ItemIdentity::inspect_in(&to, mounts) {
            Ok(current) if expected.same_item(&current) => current,
            Ok(_) => {
                rollback_err = Some(FleaError {
                    where_: "redo".into(),
                    path: to.to_string_lossy().into_owned(),
                    msg: "a staged item was replaced before it could be restored".into(),
                });
                break;
            }
            Err(err) => {
                rollback_err = Some(err);
                break;
            }
        };
        if let Err(err) = renamecompat::rename_path(&to, &from) {
            rollback_err = Some(err);
            break;
        }
        let restored = ItemIdentity::inspect_in(&from, mounts).unwrap_or_else(|_| current.clone());
        state.steps.pop();
        if state.live.remove(&to).is_some() && is_staged(&to, staged) {
            parked -= 1;
        }
        if state.live.insert(from.clone(), restored.clone()).is_none() && is_staged(&from, staged) {
            parked += 1;
        }
        if expected.unchanged_for_move(&current) {
            state.chain.record(&expected, &restored);
            state.changes.push((expected, restored));
        }
        if let Some(parent) = from.parent() {
            dirs.insert(parent.to_path_buf());
        }
    }
    for dir in dirs {
        let mut durability = Durability::begin(&dir);
        durability.touch(&dir);
        let _ = durability.flush_dirs();
    }
    if parked == 0 {
        return;
    }
    // The loop leaves items parked only when it stopped early, so this is the one walk that names them.
    let remaining = parked_staged(&state.live, staged);
    state.notes.push(match rollback_err {
        Some(err) => format!(
            "could not restore staged items: {}; staged copies remain under {remaining}. Undo restores them.",
            err.msg
        ),
        None => format!("staged copies remain under {remaining}. Undo restores them."),
    });
}

#[cfg(test)]
type StepHook = Box<dyn FnMut(usize, &std::sync::atomic::AtomicBool)>;
#[cfg(test)]
type RenameHook = Box<dyn FnMut(usize)>;

#[cfg(test)]
thread_local! {
    static AFTER_STEP: std::cell::RefCell<Option<StepHook>> = const { std::cell::RefCell::new(None) };
    static AFTER_RENAME: std::cell::RefCell<Option<RenameHook>> = const { std::cell::RefCell::new(None) };
    static FAIL_AFTER_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Clears both hooks, so a test that panics leaves none behind for the next one on its thread.
#[cfg(test)]
pub(super) struct HookGuard;

#[cfg(test)]
impl Drop for HookGuard {
    fn drop(&mut self) {
        AFTER_STEP.with(|slot| *slot.borrow_mut() = None);
        AFTER_RENAME.with(|slot| *slot.borrow_mut() = None);
        FAIL_AFTER_READ.with(|flag| flag.set(false));
    }
}

#[cfg(test)]
pub(super) fn on_after_step(
    hook: impl FnMut(usize, &std::sync::atomic::AtomicBool) + 'static,
) -> HookGuard {
    AFTER_STEP.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
    HookGuard
}

// Runs between a landed rename and the read of its new identity, the gap a stalled mount falls into.
#[cfg(test)]
pub(super) fn on_after_rename(hook: impl FnMut(usize) + 'static) -> HookGuard {
    AFTER_RENAME.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
    HookGuard
}

#[cfg(test)]
pub(super) fn run_after_step(index: usize, cancel: &std::sync::atomic::AtomicBool) {
    AFTER_STEP.with(|slot| {
        if let Some(hook) = slot.borrow_mut().as_mut() {
            hook(index, cancel);
        }
    });
}

#[cfg(test)]
pub(crate) fn run_after_rename(index: usize) {
    AFTER_RENAME.with(|slot| {
        if let Some(hook) = slot.borrow_mut().as_mut() {
            hook(index);
        }
    });
}

#[cfg(test)]
pub(super) fn fail_next_after_read() {
    FAIL_AFTER_READ.with(|flag| flag.set(true));
}

#[cfg(test)]
pub(super) fn take_fail_after_read() -> bool {
    FAIL_AFTER_READ.with(|flag| flag.replace(false))
}
