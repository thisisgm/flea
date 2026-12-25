use crate::backend::extclass::refuses_folder_sizes;
use crate::backend::listing::Listing;
use crate::backend::meta::Stat;
#[cfg(test)]
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

// A directory over this deadline answers with what it saw, marked partial: a floor, not a wrong exact number.
pub(super) const DEADLINE_MS: u64 = 2000;
// corner: a size sort blocks the loop for this long at worst, so folders past it sort by their floor.
pub const SORT_BUDGET_MS: u64 = 250;

#[derive(Clone, Copy, Debug)]
pub struct DirSize {
    pub bytes: u64,
    pub partial: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CachedSize {
    Unpinned(u64),
    Watched(u64),
    WorkerUnpinned(u64),
    WorkerFloor(u64),
}

impl CachedSize {
    pub fn size(self) -> DirSize {
        match self {
            Self::Unpinned(bytes) | Self::Watched(bytes) | Self::WorkerUnpinned(bytes) => DirSize {
                bytes,
                partial: false,
            },
            Self::WorkerFloor(bytes) => DirSize {
                bytes,
                partial: true,
            },
        }
    }
}

pub use pass::Known;

pub type SortSizes = Vec<Option<SortSize>>;

#[derive(Clone, Copy, Debug)]
pub struct SortSize {
    pub size: DirSize,
    pub cached: Option<CachedSize>,
}

impl SortSize {
    pub(super) fn walked(size: DirSize) -> Self {
        Self {
            size,
            cached: (!size.partial).then_some(CachedSize::Unpinned(size.bytes)),
        }
    }
}

// A partial walk is a floor and sorts as one, with no special case in the comparison.
pub fn walked_bytes(walked: &[Option<SortSize>], row: usize) -> u64 {
    walked
        .get(row)
        .and_then(|w| *w)
        .map(|w| w.size.bytes)
        .unwrap_or(0)
}

// One shared deadline bounds the whole folder pass; non-directory rows stay None.
fn walk_all_known(base: &Path, l: &Listing, deadline: Instant, known: &Known) -> SortSizes {
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mounts = super::iomount::mount_body();
    let stop = || Instant::now() >= deadline;
    walk_unknown(base, l, known, workers, |path| match &known.pass {
        Some(pass) => pass.walk(path, &stop, &mounts),
        None => walk_display(path, &stop, &mounts),
    })
}

fn walk_unknown(
    base: &Path,
    listing: &Listing,
    known: &Known,
    workers: usize,
    walk: impl Fn(&Path) -> DirSize + Sync,
) -> SortSizes {
    let mut out = vec![None; listing.len()];
    let mut work = Vec::new();
    for (row, slot) in out.iter_mut().enumerate() {
        if !listing.is_dir(row) {
            continue;
        }
        if !known.is_empty()
            && let Some(&cached) = known.get(&listing.path(base, row))
        {
            *slot = Some(SortSize {
                size: cached.size(),
                cached: Some(cached),
            });
            continue;
        }
        work.push(row);
    }
    let next = AtomicUsize::new(0);
    let take_work = || {
        let mut done = Vec::new();
        while let Some(&row) = work.get(next.fetch_add(1, Ordering::Relaxed)) {
            done.push((row, SortSize::walked(walk(&listing.path(base, row)))));
        }
        done
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..workers.min(work.len()))
            .map(|_| scope.spawn(take_work))
            .collect();
        for worker in workers {
            for (row, size) in worker
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            {
                out[row] = Some(size);
            }
        }
    });
    out
}

pub fn sort_walk_known(
    base: &Path,
    class: &str,
    l: &Listing,
    stats: &[Stat],
    deadline: Instant,
    known: &Known,
) -> SortSizes {
    #[cfg(test)]
    let deadline = if EXPIRE_SORT_WALK.get() {
        Instant::now()
    } else {
        deadline
    };
    if !refuses_folder_sizes(class) {
        return walk_all_known(base, l, deadline, known);
    }
    // A share or phone sorts folders by entry size without walking them.
    (0..l.len())
        .map(|i| {
            l.is_dir(i).then(|| {
                SortSize::walked(DirSize {
                    bytes: stats[i].size,
                    partial: true,
                })
            })
        })
        .collect()
}

#[cfg(test)]
pub fn walk_all(base: &Path, l: &Listing, deadline: Instant) -> Vec<Option<DirSize>> {
    walk_all_known(base, l, deadline, &Known::new())
        .into_iter()
        .map(|item| item.map(|result| result.size))
        .collect()
}

#[cfg(test)]
pub fn sort_walk(
    base: &Path,
    class: &str,
    l: &Listing,
    stats: &[Stat],
    deadline: Instant,
) -> Vec<Option<DirSize>> {
    sort_walk_known(base, class, l, stats, deadline, &Known::new())
        .into_iter()
        .map(|item| item.map(|result| result.size))
        .collect()
}

// walk_until is the testable core: a test passes an already-past deadline to force partial without waiting 2000 ms.
pub fn walk(path: &Path) -> DirSize {
    walk_until(path, Instant::now() + Duration::from_millis(DEADLINE_MS))
}

pub fn walk_until(path: &Path, deadline: Instant) -> DirSize {
    walk_display(
        path,
        &|| Instant::now() >= deadline,
        &super::iomount::mount_body(),
    )
}

// The size worker walks through dirsizewatch::walk_watched; this unarmed form keeps the walk's own tests.
#[cfg(test)]
pub fn walk_cancellable(path: &Path, deadline: Instant, cancelled: &impl Fn() -> bool) -> DirSize {
    if cancelled() {
        return DirSize {
            bytes: 0,
            partial: true,
        };
    }
    walk_display(
        path,
        &|| cancelled() || Instant::now() >= deadline,
        &super::iomount::mount_body(),
    )
}

// A row can itself be a remote mount under a local pane; the walk's device boundary cannot protect its starting folder.
fn walk_display(path: &Path, stop: &dyn Fn() -> bool, mounts: &str) -> DirSize {
    walk_display_with(path, Stop::Local(stop), mounts, None, None).0
}

// `arm` hears each folder before its read, never on a netfs::inotify_blind tree; the flag says a counted file may have a name outside it.
#[cfg(test)]
pub(super) fn walk_display_armed(
    path: &Path,
    stop: &dyn Fn() -> bool,
    mounts: &str,
    arm: Arm<'_>,
) -> (DirSize, bool) {
    walk_display_with(path, Stop::Local(stop), mounts, arm, None)
}

pub(crate) enum RowAccess {
    Refuse { size: u64 },
    Local { entry: Option<stat::Entry>, blind: bool },
}

pub(crate) fn probe_row_access(path: &Path, mounts: &str) -> RowAccess {
    let by_path = super::mountinfo::mount_type_in(path, mounts);
    // Refuse autofs, GVFS shares/phones and lexical network mounts before stat::at hits them.
    if by_path.as_deref() == Some("autofs")
        || super::extclass::gvfs_class(path).is_some_and(refuses_folder_sizes)
        || by_path
            .as_deref()
            .is_some_and(super::netfs::is_network_fstype)
    {
        return RowAccess::Refuse { size: 0 };
    }
    let entry = stat::at(path);
    // A symlinked pane can spell another path, so its row's device is checked beside its lexical mount.
    let kinds = [
        by_path,
        entry
            .as_ref()
            .and_then(|meta| super::mountinfo::fstype_for_dev(meta.dev, mounts)),
    ];
    let automount = entry.as_ref().is_some_and(|meta| meta.automount)
        || kinds.iter().flatten().any(|kind| kind == "autofs");
    let remote = automount
        || kinds
            .iter()
            .flatten()
            .any(|kind| super::netfs::is_network_fstype(kind));
    if remote {
        let size = if automount { 0 } else { entry.map(|meta| meta.size).unwrap_or(0) };
        return RowAccess::Refuse { size };
    }
    let blind = kinds
        .iter()
        .flatten()
        .any(|kind| super::netfs::inotify_blind(kind));
    RowAccess::Local { entry, blind }
}

pub(super) fn walk_display_with(
    path: &Path,
    stop: Stop<'_>,
    mounts: &str,
    arm: Arm<'_>,
    pin: PinFolder<'_>,
) -> (DirSize, bool) {
    let (entry, blind) = match probe_row_access(path, mounts) {
        RowAccess::Refuse { size } => {
            return (
                DirSize {
                    bytes: size,
                    partial: true,
                },
                false,
            );
        }
        RowAccess::Local { entry, blind } => (entry, blind),
    };
    let options = traversal::Options {
        stop,
        dev_of: None,
        progress: None,
        arm: arm.filter(|_| !blind),
        pin: pin.filter(|_| !blind),
        sync: false,
    };
    let tally = traversal::walk_from(path, options, entry);
    (
        DirSize {
            bytes: tally.bytes,
            partial: tally.partial,
        },
        tally.linked,
    )
}

// Issue F1e: a copy's walk answers to the copy and not to a clock. The listing needs a floor inside
// two seconds; the transfer needs the whole total, however long the tree takes, or it draws no
// estimate at all, so the stop it is given is its own cancel rather than a deadline.
pub fn walk_while(path: &Path, stop: &(dyn Fn() -> bool + Sync)) -> DirSize {
    let tally = walk_counted(path, stop, None);
    DirSize {
        bytes: tally.bytes,
        partial: tally.partial,
    }
}

// What a walk has counted so far: bytes include the start's own entry, items are the entries below it.
#[derive(Clone, Copy, Debug)]
pub struct Tally {
    pub bytes: u64,
    pub items: u64,
    pub partial: bool,
    // A counted regular file has a name outside the tree, or the walk could not tell, so a write through it may fire no watch here.
    pub linked: bool,
}

// The running tally goes to `report` at most once per `every`, never per entry; `entering` hears each folder before its listing.
pub struct Progress<'a> {
    pub every: Duration,
    pub report: &'a mut dyn FnMut(&Tally),
    pub entering: Option<&'a dyn Fn(&Path)>,
}

// The properties card counts a folder's contents with the same walk, answering to its own stop and progress.
pub fn walk_counted<'a>(
    path: &Path,
    stop: &'a (dyn Fn() -> bool + Sync),
    progress: Option<Progress<'a>>,
) -> Tally {
    let options = traversal::Options {
        stop: Stop::Shared(stop),
        dev_of: None,
        progress,
        arm: None,
        pin: None,
        sync: true,
    };
    traversal::walk_from(path, options, stat::probe(path, true))
}

// One lookup override for tests; None takes the entry's own device, so production pays no indirection.
pub(super) type DevLookup<'a> = Option<&'a dyn Fn(&Path) -> Option<u64>>;
pub(super) type Arm<'a> = Option<&'a dyn Fn(&Path, &Path)>;

pub(super) type PinFolder<'a> = Option<&'a dyn Pin>;

#[derive(Clone, Copy)]
pub(super) enum Stop<'a> {
    Local(&'a dyn Fn() -> bool),
    Shared(&'a (dyn Fn() -> bool + Sync)),
}

impl Stop<'_> {
    pub(in crate::backend) fn requested(self) -> bool {
        match self {
            Self::Local(stop) => stop(),
            Self::Shared(stop) => stop(),
        }
    }
}

#[path = "dirsizepass.rs"]
pub mod pass;

#[path = "dirsizestat.rs"]
pub(crate) mod stat;

#[path = "dirsizewalk.rs"]
mod traversal;
#[cfg(test)]
use traversal::same_device;
pub(in crate::backend) use traversal::{for_each_entry, for_each_held, Pin};
pub(super) use traversal::walk_core;

#[cfg(test)]
fn walk_while_with(path: &Path, stop: &dyn Fn() -> bool, dev_of: DevLookup<'_>) -> DirSize {
    let tally = walk_core(path, stop, dev_of, None);
    DirSize {
        bytes: tally.bytes,
        partial: tally.partial,
    }
}

#[cfg(test)]
#[path = "dirsize_race_tests.rs"]
mod race_tests;

#[cfg(test)]
#[path = "dirsize_gh368_tests.rs"]
mod gh368_tests;

#[cfg(test)]
#[path = "dirsize_blind_tests.rs"]
mod blind_tests;

#[cfg(test)]
#[path = "dirsize_mount_tests.rs"]
mod mount_tests;

#[cfg(test)]
#[path = "dirsize_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "dirsize_sort_tests.rs"]
mod sort_tests;

#[cfg(test)]
thread_local! {
    pub(super) static EXPIRE_SORT_WALK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
