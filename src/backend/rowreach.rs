//! Rows of a local listing that live on a server: read as every other row is, but on a reader that is left behind when the server goes silent.
use super::{window, Listing, NameBuffer, StatDirectory};
use crate::backend::extclass::gvfs_class;
use crate::backend::iomount;
use crate::backend::mountinfo::{ByParent, MountRef, MountTable};
use flea::bytename::{text_path, ExactText as _};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Instant;

#[path = "rowreach_recovery.rs"]
mod recovery;
#[path = "rowreach_slots.rs"]
mod slots;
pub(in crate::backend) use recovery::{Notice, Recovery};
#[path = "rowreach_read.rs"]
mod reader;
pub(in crate::backend) use reader::{read, tell};
#[cfg(test)]
use reader::FIRST_WAIT;

// Only a scanned folder can be refreshed by a late read.
pub(in crate::backend) fn again(l: &Listing) -> Option<&Arc<Recovery>> {
    l.base_ino.is_some().then(|| l.row_recovery.get_or_init(Arc::default))
}

thread_local! {
    static MOUNTS: RefCell<Option<Arc<MountTable>>> = const { RefCell::new(None) };
}

// List and window requests already fetched mountinfo to classify their base.
pub(in crate::backend) fn with_mounts<T>(table: &Arc<MountTable>, read: impl FnOnce() -> T) -> T {
    struct Restore(Option<Arc<MountTable>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            MOUNTS.set(self.0.take());
        }
    }
    let _restore = Restore(MOUNTS.replace(Some(Arc::clone(table))));
    read()
}

fn mounts() -> Option<Arc<MountTable>> {
    MOUNTS.with_borrow(Clone::clone).or_else(|| iomount::mount_table().ok())
}

// An idle automount asks its server on the first look inside. The one of the kernel in /proc is on every machine.
fn is_server(mount: &MountRef<'_>) -> bool {
    mount.is_network() || mount.is_autofs() && !mount.mount().starts_with("/proc")
}

pub(in crate::backend) fn has_server(table: &MountTable) -> bool {
    network(table).next().is_some()
}

pub(in crate::backend) fn has_blocking_mount(table: &MountTable) -> bool {
    table.mounts().any(|mount| mount.can_wedge() || mount.is_autofs() && !mount.mount().starts_with("/proc"))
}

fn network(table: &MountTable) -> impl Iterator<Item = &Path> {
    table.mounts().filter(is_server).filter_map(|mount| {
        let path = mount.mount();
        table.enclosing_raw(path).as_ref().is_some_and(is_server).then_some(path)
    })
}

// The server a filesystem id belongs to, for reads that follow a row's stat.
pub(in crate::backend) fn server_of(dev: u64) -> Option<PathBuf> {
    let table = iomount::mount_table().ok()?;
    let mount = table.by_dev(dev).filter(|mount| mount.is_network())?;
    Some(mount.mount().to_path_buf())
}

// The rows of one pass that a server answers for, by the mount table alone.
pub(super) struct Reach<'a> {
    table: Arc<MountTable>,
    top: &'a Path,
    base: &'a Path,
    listing: &'a Listing,
    real: OnceLock<PathBuf>,
    // The server the whole listing is read from, whose reads are bounded already.
    own: OnceLock<Option<PathBuf>>,
    away: HashMap<String, PathBuf>,
    // Links met in the pass that lead to a server: their own facts are local, their target is not.
    links: Mutex<HashMap<String, PathBuf>>,
}

impl<'a> Reach<'a> {
    fn of(base: &'a Path, l: &'a Listing, rows: Range<usize>) -> Option<Reach<'a>> {
        Reach::over((base, l), base, l, rows)
    }

    // `top` is the folder the listing shows and `base` the one its rows sit in, which an open outline folder makes two.
    pub(super) fn under(top: &'a Path, root: &'a Listing, base: &'a Path, l: &Listing) -> Option<Reach<'a>> {
        Reach::over((top, root), base, l, 0..l.len())
    }

    fn over(
        (top, listing): (&'a Path, &'a Listing),
        base: &'a Path,
        l: &Listing,
        rows: Range<usize>,
    ) -> Option<Reach<'a>> {
        if rows.is_empty() || !l.gio_meta.is_empty() && rows.clone().all(|i| l.gio_for(i).is_some())
        {
            return None;
        }
        let table = mounts()?;
        let (nested, real) = if l.named_paths {
            // Even a single component can name a mount. Classify every named row as listpaths does.
            (true, OnceLock::new())
        } else {
            let mut mounts = network(&table).peekable();
            mounts.peek()?;
            let nested = (rows.len() != l.len()
                || memchr::memchr(b'/', l.names.as_bytes()).is_some())
                && rows.clone().any(|row| l.name(row).contains('/'));
            // Regular directory entries can still be file bind mounts.
            let real = if top == base
                && !nested
                && !l.spans[rows.clone()]
                    .iter()
                    .any(|span| span.is_dir || span.is_symlink())
            {
                let resolved = table.resolve_path(base);
                if !mounts.any(|mount| mount.starts_with(&resolved)) {
                    return None;
                }
                OnceLock::from(resolved.into_owned())
            } else {
                OnceLock::new()
            };
            (nested, real)
        };
        let mut reach = Reach {
            table,
            top,
            base,
            listing,
            real,
            own: OnceLock::new(),
            away: HashMap::new(),
            links: Mutex::default(),
        };
        reach.away = reach.rows(l, rows, nested);
        Some(reach)
    }

    fn rows(&self, l: &Listing, rows: Range<usize>, nested: bool) -> HashMap<String, PathBuf> {
        let every = (self.top != self.base)
            .then(|| self.server(self.real()))
            .flatten();
        if every.is_none() && !nested {
            let real = self.real();
            let leaves: Vec<_> = network(&self.table)
                .filter(|mount| mount.parent() == Some(real))
                .filter_map(|mount| Some((mount, mount.file_name()?.exact_text())))
                .collect();
            if leaves.is_empty() {
                return HashMap::new();
            }
            let uncached = |row: &usize| l.gio_meta.is_empty() || l.gio_for(*row).is_none();
            return rows
                .filter(uncached)
                .filter_map(|row| {
                    let name = l.name(row);
                    let mount = leaves
                        .iter()
                        .find(|(_, leaf)| *leaf == name)
                        .and_then(|(mount, _)| self.server(mount))?;
                    Some((name.to_string(), mount))
                })
                .collect();
        }
        let walked = l.search_links
            && nested
            && network(&self.table).any(|mount| mount.starts_with(self.real()));
        let mut parents = ByParent::new(Arc::clone(&self.table));
        let uncached = |row: &usize| l.gio_meta.is_empty() || l.gio_for(*row).is_none();
        rows.filter(uncached).filter_map(|row| {
            let name = l.name(row);
            let mount = if every.is_some() {
                every.clone()
            } else if l.search_links {
                // A search walks real folders only, so the name spells the place.
                walked.then(|| self.server(&self.real().join(text_path(name)))).flatten()
            } else {
                let (mount, blocking) = parents.classify_nofollow(&self.base.join(text_path(name)));
                if l.named_paths && blocking { Some(mount) } else { self.server(&mount) }
            };
            mount.map(|mount| (name.to_string(), mount))
        })
        .collect()
    }

    fn real(&self) -> &Path {
        self.real
            .get_or_init(|| self.table.resolve_path(self.base).into_owned())
    }

    // Ordinary scans exclude local pools and disks. History has no enclosing scan deadline.
    fn mount(&self, resolved: &Path) -> Option<PathBuf> {
        let (mount, blocking) = self.table.classify_resolved(resolved);
        if self.listing.named_paths && blocking {
            return Some(mount.into_owned());
        }
        let served = gvfs_class(&mount).is_some() || self.table.enclosing_raw(&mount).as_ref().is_some_and(is_server);
        served.then(|| mount.into_owned())
    }

    fn server(&self, resolved: &Path) -> Option<PathBuf> {
        let mount = self.mount(resolved)?;
        let own = self.own.get_or_init(|| {
            if self.top == self.base {
                self.mount(self.real())
            } else {
                self.mount(&self.table.resolve_path(self.top))
            }
        });
        (Some(&mount) != own.as_ref()).then_some(mount)
    }

    pub(super) fn holds(&self, name: &str) -> bool {
        !self.away.is_empty() && self.away.contains_key(name)
    }

    // `text` is the link's own, read already; a nested name or lost bytes in it make the walk start at the link.
    pub(super) fn leads_away(&self, name: &str, text: &str) -> bool {
        let named = name.contains('/') || text.is_empty() || text.contains(char::REPLACEMENT_CHARACTER);
        let tail = if named { text_path(name) } else { Path::new(text).into() };
        let from = if tail.is_absolute() { Path::new("/") } else { self.real() };
        let (target, _) = self.table.classify_under(from, &tail);
        let Some(mount) = self.server(&target) else {
            return false;
        };
        let mut links = self.links.lock().unwrap_or_else(PoisonError::into_inner);
        links.insert(name.to_string(), mount);
        true
    }

    // Reads the servers' rows into their places. One whose server stays silent keeps what the pass gave it.
    pub(super) fn fill<T: Clone + Default + PartialEq + Send + Sync + 'static>(self, l: &Listing, start: usize, out: &mut [T], one: One<T>) {
        let mut away = self.away;
        away.extend(self.links.into_inner().unwrap_or_else(PoisonError::into_inner));
        if away.is_empty() {
            return;
        }
        let (ats, jobs): (Vec<_>, Vec<_>) = (0..out.len())
            .filter_map(|at| {
                let row = start + at;
                if !l.gio_meta.is_empty() && l.gio_for(row).is_some() {
                    return None;
                }
                let name = l.name(row);
                Some((at, (away.get(name)?.clone(), name.to_string(), out[at].clone())))
            })
            .unzip();
        let one = move |dir: &StatDirectory<'_>, name: &String, buf: &mut NameBuffer| one(dir, name, buf);
        if !jobs.is_empty() {
            let path = |name: &String| self.base.join(text_path(name));
            let read = read(self.base, again(self.listing), l.search_links, jobs, one, path);
            for (at, value) in ats.into_iter().zip(read) {
                if let Some(value) = value {
                    out[at] = value;
                }
            }
        }
        window::current_pace().iter().for_each(|pace| pace.beat());
    }
}

type One<T> = fn(&StatDirectory<'_>, &str, &mut NameBuffer) -> T;

// Whether a server answers for any of these rows.
pub(in crate::backend) fn served(base: &Path, l: &Listing, rows: Range<usize>) -> bool {
    Reach::of(base, l, rows).is_some_and(|reach| !reach.away.is_empty())
}

// One pass over a listing's rows: `run` reads the local ones, then the servers' are read with `one` into their places and the pass's cost.
pub(super) fn pass<T: Clone + Default + PartialEq + Send + Sync + 'static>(
    base: &Path,
    l: &Listing,
    rows: Range<usize>,
    one: One<T>,
    run: impl FnOnce(StatDirectory<'_>) -> (Vec<T>, f64),
) -> (Vec<T>, f64) {
    let start = rows.start;
    let reach = Reach::of(base, l, rows);
    let (mut out, ms) = run(StatDirectory::reaching(base, reach.as_ref()));
    let began = Instant::now();
    if let Some(reach) = reach {
        reach.fill(l, start, &mut out, one);
    }
    (out, ms + began.elapsed().as_secs_f64() * 1000.0)
}

#[cfg(test)]
#[path = "rowreach_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "rowreach_recovery_tests.rs"]
mod recovery_tests;
