//! Looks at chosen items: a local one by its path, a server's by folder on a paced worker, so a silent server never holds the next choice.
use super::{Held, O_PATH};
use crate::backend::collide::names::probe_while_reading;
use crate::backend::mountinfo::{ByParent, MountTable};
use crate::backend::trashmanifest::Cancellation;
use crate::backend::{gvfslist, gvfsroot, iomount, meta};
use flea::bytename::ExactText as _;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LOOKS_AT_ONCE: usize = 8;
// Fewer looks than this cost less than reading their folder.
const FOLDER_READ_FROM: usize = 8;
// The folder size, about 400 names, that one look over sshfs is worth.
const SSHFS_BYTES_PER_LOOK: u64 = 16 * 1024;
// A look the kernel or sshfs still holds answers far below this; a round trip does not.
const ASKED_THE_SERVER: Duration = Duration::from_millis(3);
const ROW_ATTRS: &str = "standard::type,standard::size,unix::inode";

// One item of an SMB folder read, with the server's own file number.
#[derive(Clone, Copy)]
pub(super) struct Row {
    pub(super) inode: u64,
    pub(super) bytes: u64,
    pub(super) dir: bool,
}

pub(super) trait Item: Clone + Send + Sync + 'static {
    const FOLDER_READ_FROM: usize;
    fn path(&self) -> &Path;
    // Whether a folder row can answer for this item.
    fn takes_row(&self) -> bool;
}
impl Item for PathBuf {
    const FOLDER_READ_FROM: usize = FOLDER_READ_FROM;
    fn path(&self) -> &Path {
        self
    }
    fn takes_row(&self) -> bool {
        true
    }
}
impl Item for Arc<Held> {
    const FOLDER_READ_FROM: usize = 1;
    fn path(&self) -> &Path {
        &self.path
    }
    fn takes_row(&self) -> bool {
        self.listed.is_some()
    }
}

fn mounts() -> Arc<MountTable> {
    iomount::mount_table().unwrap_or_else(|_| MountTable::empty())
}

// Runs a check of a few looks where path lives; it calls its argument after each answer.
pub(super) fn guarded<T: Send + 'static>(
    path: &Path,
    check: impl FnOnce(&dyn Fn()) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    iomount::call_paced_in(path, &mounts(), "picker", silence(), move |pace| {
        check(&|| pace.beat())
    })
    .map_err(|error| error.msg)?
}

// One look at every item, answered in the order given; `look` gets the path to use now and the item's folder row, if one was read.
pub(super) fn each<I: Item, T: Send + 'static>(
    items: &[I],
    cancel: &Cancellation,
    look: impl Fn(&I, &Path, Option<&Row>) -> T + Copy + Send + Sync + 'static,
) -> Result<Vec<T>, String> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let table = mounts();
    let mut parents = ByParent::new(Arc::clone(&table));
    let mut seen = Vec::with_capacity(items.len());
    let mut folders: BTreeMap<(PathBuf, &Path), Vec<usize>> = BTreeMap::new();
    for (index, item) in items.iter().enumerate() {
        cancel.check()?;
        let path = item.path();
        seen.push(match (parents.classify(path), path.parent()) {
            ((mount, true), Some(folder)) => {
                folders.entry((mount, folder)).or_default().push(index);
                None
            }
            _ => Some(look(item, path, None)),
        });
    }
    for ((mount, folder), mut indexes) in folders {
        cancel.check()?;
        let wanting = indexes.iter().filter(|at| items[**at].takes_row()).count();
        if wanting >= I::FOLDER_READ_FROM && gvfsroot::gvfs_numbers_files(folder) {
            let rows = folder_rows(folder, &table)?;
            indexes.retain(|at| {
                let item = &items[*at];
                let row = item.path().file_name().and_then(|name| rows.get(name.as_bytes()));
                seen[*at] = row.filter(|_| item.takes_row()).map(|row| look(item, item.path(), Some(row)));
                seen[*at].is_none()
            });
        }
        let rest: Vec<I> = indexes.iter().map(|at| items[*at].clone()).collect();
        let Some(first) = rest.first().map(|item| item.path().to_path_buf()) else { continue };
        let (folder, cancel) = (folder.to_path_buf(), cancel.clone());
        let looked = iomount::call_paced_in(&first, &table, "picker", silence(), move |pace| {
            side_by_side(&mount, &folder, &rest, pace, &cancel, look)
        })
        .map_err(|error| error.msg)?;
        for (at, answer) in indexes.into_iter().zip(looked) {
            seen[at] = answer;
        }
    }
    cancel.check()?;
    seen.into_iter().collect::<Option<_>>().ok_or_else(|| "The check stopped.".into())
}

// Every name of a path is asked again a second later on a desktop mount, so the folder is walked once and held.
fn hold_folder(mount: &Path, folder: &Path, pace: &iomount::Pace) -> Option<File> {
    let open = |path: &Path| {
        let held = File::options().read(true).custom_flags(O_PATH).open(path).ok();
        pace.beat();
        held
    };
    let Ok(below) = folder.strip_prefix(mount) else {
        return open(folder);
    };
    below.iter().try_fold(open(mount)?, |held, name| open(&within(&held).join(name)))
}

fn within(folder: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd()))
}

// sshfs keeps what a folder read brings, and says nothing until it has all of it; asked name by name it answers one at a time.
pub(crate) fn folder_first(mount: &Path, folder: &Path, size: Option<u64>, looks: usize, pace: &Arc<iomount::Pace>) {
    let worth = looks as u64 * SSHFS_BYTES_PER_LOOK;
    if pace.is_sshfs() && looks >= FOLDER_READ_FROM && size.is_some_and(|size| size <= worth) {
        let beside = folder.parent().filter(|up| up.starts_with(mount)).map(Path::to_path_buf);
        let _reading = probe_while_reading(folder, beside, pace, silence() / 5);
        meta::drain_dir(folder, Some(pace));
    }
}

fn side_by_side<I: Item, T: Send>(
    mount: &Path,
    folder: &Path,
    items: &[I],
    pace: &Arc<iomount::Pace>,
    cancel: &Cancellation,
    look: impl Fn(&I, &Path, Option<&Row>) -> T + Sync,
) -> Vec<Option<T>> {
    let held = hold_folder(mount, folder, pace);
    let one = |item: &I| {
        if pace.stopped() || cancel.check().is_err() {
            return None;
        }
        let at = match (&held, item.path().file_name()) {
            (Some(folder), Some(name)) => within(folder).join(name),
            _ => item.path().to_path_buf(),
        };
        let seen = look(item, &at, None);
        pace.beat();
        Some(seen)
    };
    let started = Instant::now();
    let mut seen = vec![one(&items[0])];
    if started.elapsed() >= ASKED_THE_SERVER {
        let bytes = held.as_ref().and_then(|held| held.metadata().ok()).map(|folder| folder.len());
        folder_first(mount, folder, bytes, items.len(), pace);
    }
    seen.resize_with(items.len(), || None);
    let share = items.len().div_ceil(LOOKS_AT_ONCE);
    std::thread::scope(|scope| {
        for (seen, items) in seen[1..].chunks_mut(share).zip(items[1..].chunks(share)) {
            let one = &one;
            scope.spawn(move || seen.iter_mut().zip(items).for_each(|(seen, item)| *seen = one(item)));
        }
    });
    seen
}

// The files and folders of an SMB folder by name; links and whatever gio could not read are left to a look of their own.
fn folder_rows(folder: &Path, table: &MountTable) -> Result<HashMap<Vec<u8>, Row>, String> {
    let (gio, path) = (gvfslist::gio_bin(), folder.exact_text().into_owned());
    // gio is as silent about a big folder as about a dead server, so it gets the listing's own limit, kept by the pace.
    let limit = gvfslist::GIO_TIMEOUT;
    let read = iomount::call_paced_in(folder, table, "picker", limit, move |pace| {
        let had = Cell::new(0);
        gvfslist::raw_output_with(&path, &gio, ROW_ATTRS, limit * 2, Some(&|so_far| {
            if so_far.len() > had.replace(so_far.len()) {
                pace.beat();
            }
            pace.stopped()
        }))
    })
    .map_err(|error| error.msg)?;
    let text = read.ok().and_then(|(bytes, _)| String::from_utf8(bytes).ok());
    Ok(text.iter().flat_map(|text| text.lines()).filter_map(numbered).collect())
}

// Sample input: "smb://nas/share/a.txt\t3\t(regular)\tunix::inode=2107075".
fn numbered(line: &str) -> Option<(Vec<u8>, Row)> {
    let (_, number) = line.splitn(4, '\t').nth(3)?.rsplit_once("unix::inode=")?;
    let inode = number.trim().parse().ok().filter(|inode| *inode != 0)?;
    let row = gvfslist::parse_raw_line(line).ok()?;
    let dir = row.kind == gvfslist::RowKind::Directory;
    (dir || row.kind == gvfslist::RowKind::Regular)
        .then_some((row.name, Row { inode, bytes: row.size, dir }))
}

#[cfg(not(test))]
fn silence() -> Duration {
    iomount::CALL_DEADLINE
}
#[cfg(test)]
pub(super) use tests::silence;

#[cfg(test)]
#[path = "picker_looks_tests.rs"]
pub(super) mod tests;
