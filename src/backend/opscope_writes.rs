// Gate for Trash, delete, duplicate, link and permissions: each still takes the one slot, but passes a job it cannot touch.
use super::roots::trash_scope_in;
use super::*;
use crate::backend::collide::{Ask, Collide};

// Each folder of a selection is resolved on the loop, so a search selection from more folders than this waits.
const MAX_FOLDERS: usize = 1_000;
// Links with more names than this count as filling their whole folder.
const MAX_STARTS: usize = 64;

#[derive(Default)]
pub(super) struct Touch {
    // Moved, removed or changed as a whole.
    pub(super) items: Vec<PathBuf>,
    // Written into under names the worker picks later.
    pub(super) folders: Vec<PathBuf>,
    // A folder that gets new items, and what each of their names starts with.
    pub(super) made: Option<(PathBuf, Vec<String>)>,
}

pub(crate) fn blocks_items(ops: &Ops, items: &[PathBuf]) -> bool {
    blocks_touch(ops, |_| Some(Touch { items: items.to_vec(), ..Touch::default() }))
}

pub(crate) fn blocks_trash(ops: &Ops, items: &[PathBuf]) -> bool {
    blocks_touch(ops, |table| with_trash(items, items, table))
}

pub(crate) fn blocks_duplicate(ops: &Ops, path: &str, items: &[PathBuf]) -> bool {
    blocks_touch(ops, |_| {
        let path = flea::bytename::exact(path);
        let made = Some((path.parent()?.to_path_buf(), vec![copy_start(&path)?]));
        Some(Touch { items: items.to_vec(), made, ..Touch::default() })
    })
}

pub(crate) fn blocks_link(ops: &Ops, items: &[PathBuf], dest: &Path, ask: &Ask) -> bool {
    let replaces = |word: &String| Collide::from_word(word) == Collide::Replace;
    blocks_touch(ops, |table| {
        let mut touch = Touch { items: items.to_vec(), ..Touch::default() };
        if ask.word.iter().chain(&ask.inner).any(replaces) {
            // What Replace removes lies in dest, so it goes to a Trash of the disk dest is really on.
            let real = match resolve_dir(dest, table).ok()? {
                Place::Local(_, canon, _) => canon,
                Place::Remote(key, _) => key.mount,
            };
            touch = with_trash(items, &[real.join("replaced")], table)?;
            touch.folders.push(dest.to_path_buf());
        } else if ask.fat.is_some() || items.len() > MAX_STARTS {
            touch.folders.push(dest.to_path_buf());
        } else {
            let starts = items.iter().map(|item| copy_start(item)).collect::<Option<_>>()?;
            touch.made = Some((dest.to_path_buf(), starts));
        }
        Some(touch)
    })
}

// Only the Trash folders these items can go to: the home one and those of their own mounts.
fn with_trash(items: &[PathBuf], trashed: &[PathBuf], table: &MountTable) -> Option<Touch> {
    let home = crate::backend::hometrash::home_trash_root()?;
    let scope = trash_scope_in(trashed, home, Vec::new(), table);
    let missing = scope.sources.into_iter().skip(trashed.len());
    Some(Touch { items: items.iter().cloned().chain(missing).collect(), folders: scope.targets, made: None })
}

// What every copy name of this item starts with, however much of a long name the suffix cuts off.
fn copy_start(path: &Path) -> Option<String> {
    let longest = crate::backend::ops::copy_name(path, "copy", crate::backend::ops::NAME_TRIES)?;
    let (name, copy) = (path.file_name()?.to_str()?, longest.to_str()?);
    let same = name.chars().zip(copy.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a);
    norm_name(OsStr::new(&same.collect::<String>()))
}

fn blocks_touch(ops: &Ops, touch: impl FnOnce(&MountTable) -> Option<Touch>) -> bool {
    if ops.live.running().is_some() {
        return true;
    }
    if ops.jobs.unfinished() == 0 {
        return false;
    }
    mount_table().map_or(true, |t| touch(&t).is_none_or(|touch| touch_meets_a_job(ops, &touch, &t)))
}

pub(super) fn touch_meets_a_job(ops: &Ops, touch: &Touch, table: &MountTable) -> bool {
    let mut by_parent: HashMap<&Path, Vec<&OsStr>> = HashMap::new();
    // A menu request may carry an empty path beside its captured selection.
    for item in touch.items.iter().filter(|item| !item.as_os_str().is_empty()) {
        let (true, Some(parent), Some(name)) = (item.is_absolute(), item.parent(), item.file_name()) else {
            return true;
        };
        by_parent.entry(parent).or_default().push(name);
    }
    if by_parent.is_empty() || by_parent.len() > MAX_FOLDERS {
        return true;
    }
    let acts = by_parent
        .into_iter()
        .map(|(parent, names)| resolve_items(parent, &names, table))
        .chain(touch.folders.iter().map(|folder| resolve_folder(folder, table)))
        .chain(touch.made.iter().map(|(folder, starts)| resolve_names(folder, starts.clone(), table)))
        .collect::<Result<Vec<_>, ()>>();
    let Ok(acts) = acts else {
        return true;
    };
    Gate { table, cache: HashMap::new(), acts, aliases: table.btrfs_aliases() }.meets_a_job(ops)
}

fn resolve_items(parent: &Path, names: &[&OsStr], table: &MountTable) -> Result<Act, ()> {
    let mut act = Act::default();
    match resolve_dir(parent, table)? {
        Place::Remote(mount, chain) => {
            act.mounts.push(mount);
            act.remote_chain = chain;
        }
        Place::Local(id, canon, chain) => {
            for name in names {
                act.touch_item(&canon, name, table)?;
            }
            act.local = Some((id, canon, chain));
        }
    }
    Ok(act)
}

// Every name in the folder may be written, so a job on it, in it or above it meets the action.
fn resolve_folder(folder: &Path, table: &MountTable) -> Result<Act, ()> {
    let mut act = resolve_names(folder, vec![String::new()], table)?;
    if let Some((id, canon, _)) = &act.local {
        act.ids.insert(*id);
        act.touched.insert(canon.clone());
    }
    Ok(act)
}

fn resolve_names(folder: &Path, auto: Vec<String>, table: &MountTable) -> Result<Act, ()> {
    let mut act = resolve_items(folder, &[], table)?;
    act.auto = auto;
    Ok(act)
}
