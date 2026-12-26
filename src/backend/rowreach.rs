//! Rows of a local listing that live on a server: read as every other row is, but on a reader that is left behind when the server goes silent.
use super::{remote, statx, window, Listing, NameBuffer, StatDirectory, SLOW_PASS_MS};
use crate::backend::events::{Event, Sender};
use crate::backend::extclass::gvfs_class;
use crate::backend::iomount::{self, CALL_DEADLINE};
use crate::backend::mountinfo::{ByParent, MountRef, MountTable};
use flea::bytename::{text_path, ExactText as _};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

// How long a server may answer nothing at all before its rows go out without it.
pub(in crate::backend) const FIRST_WAIT: Duration = Duration::from_millis(500);
// The wait for a server already known to be silent.
const SILENT_WAIT: Duration = Duration::from_millis(50);
// How long a late server keeps its longer wait. A quick answer from a cache proves nothing about the next read.
const LATE_KEPT: Duration = Duration::from_secs(60);
// Reads one server holds at a time, over every request.
const READERS: usize = 2;

// What the readers of one server know about it.
struct Server {
    readers: usize,
    wait: Duration,
    late: Option<Instant>,
    silent: bool,
    // The folders shown without this server's rows, named to the loop when it answers.
    missed: BTreeSet<PathBuf>,
}

static SERVERS: Mutex<BTreeMap<PathBuf, Server>> = Mutex::new(BTreeMap::new());
static FREED: Condvar = Condvar::new();
static LOOP: OnceLock<Sender<Event>> = OnceLock::new();

type Servers = MutexGuard<'static, BTreeMap<PathBuf, Server>>;

// The loop's own channel, on which a server's return is told.
pub(in crate::backend) fn tell(events: Sender<Event>) {
    let _ = LOOP.set(events);
}

fn servers() -> Servers {
    SERVERS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn known<'a>(servers: &'a mut Servers, mount: &Path) -> &'a mut Server {
    servers.entry(mount.to_path_buf()).or_insert(Server {
        readers: 0,
        wait: FIRST_WAIT,
        late: None,
        silent: false,
        missed: BTreeSet::new(),
    })
}

impl Server {
    fn answered(&mut self) {
        self.silent = false;
        for folder in std::mem::take(&mut self.missed) {
            if let Some(events) = LOOP.get() {
                let _ = events.send(Event::PollChanged(folder));
            }
        }
    }
}

// Held until the read really returns, so a silent server never holds more than READERS of them.
struct Reader {
    mount: PathBuf,
    // For a read that returned after its wait: whether the server is back.
    back: Option<bool>,
}

impl Reader {
    // The reader and its wait, or nothing while the server holds all it may.
    fn open(mount: &Path) -> Option<(Reader, Duration)> {
        let mut servers = servers();
        let server = known(&mut servers, mount);
        if server.late.is_none_or(|late| late.elapsed() > LATE_KEPT) {
            server.wait = FIRST_WAIT;
        }
        let wait = if server.silent { SILENT_WAIT } else { server.wait };
        let full = |server: &mut Server| server.readers >= READERS && !server.silent;
        let (mut servers, _) = FREED
            .wait_timeout_while(servers, wait, |servers| servers.get_mut(mount).is_some_and(full))
            .unwrap_or_else(PoisonError::into_inner);
        let server = known(&mut servers, mount);
        (server.readers < READERS).then(|| {
            server.readers += 1;
            (Reader { mount: mount.to_path_buf(), back: None }, wait)
        })
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut servers = servers();
        let server = known(&mut servers, &self.mount);
        server.readers -= 1;
        // A quick answer beside a read that is still out can come from a cache.
        if self.back.unwrap_or(server.readers == 0) {
            server.answered();
        }
        FREED.notify_all();
    }
}

// The folder goes out without this server. A read still out tells when it returns; with none out, one just did.
fn went_without(mount: &Path, folder: Option<&Path>) {
    let mut servers = servers();
    let server = known(&mut servers, mount);
    if !server.silent {
        server.wait = (server.wait * 2).min(CALL_DEADLINE);
    }
    server.late = Some(Instant::now());
    server.silent = true;
    if let Some(folder) = folder {
        server.missed.insert(folder.to_path_buf());
    }
    if server.readers == 0 {
        server.answered();
    }
}

// Only a scanned folder can be read again; the rows of a search or of Recents come with the next window.
pub(in crate::backend) fn again<'a>(base: &'a Path, l: &Listing) -> Option<&'a Path> {
    l.base_ino.is_some().then_some(base)
}

// One answer per job in order, None where its server stayed silent. The servers are asked side by side, so they share one wait.
// `defer_links` as the rows' own listing has it: a search asks for link targets by itself, and one can be on another server.
pub(in crate::backend) fn read<J: Send + Sync + 'static, T: Default + Send + 'static>(
    base: &Path,
    folder: Option<&Path>,
    defer_links: bool,
    jobs: Vec<(PathBuf, J)>,
    one: impl Fn(&StatDirectory<'_>, &J, &mut NameBuffer) -> T + Send + Sync + 'static,
) -> Vec<Option<T>> {
    let mut out: Vec<Option<T>> = jobs.iter().map(|_| None).collect();
    let mut asks: BTreeMap<PathBuf, (Vec<usize>, Vec<J>)> = BTreeMap::new();
    for (at, (mount, job)) in jobs.into_iter().enumerate() {
        let (ats, jobs) = asks.entry(mount).or_default();
        ats.push(at);
        jobs.push(job);
    }
    let one = Arc::new(one);
    let ask = |mount: PathBuf, jobs: Vec<J>| {
        let Some((reader, wait)) = Reader::open(&mount) else {
            went_without(&mount, folder);
            return None;
        };
        let (one, owned, asked) = (Arc::clone(&one), base.to_path_buf(), Instant::now());
        let read = iomount::call_on_mount(&mount, wait, move |pace| {
            let mut reader = reader;
            let mut dir = StatDirectory::new(&owned);
            dir.defer_links = defer_links;
            let row = |k: usize, buf: &mut NameBuffer| one(&dir, &jobs[k], buf);
            let rows = remote::stat_pass_paced(0, jobs.len(), SLOW_PASS_MS, true, Some(pace), row);
            // Too late: a server that is back gives the same rows again at once. One that fails, or needs longer for them
            // than the longest wait, would miss again, so its folder is not read over and over.
            reader.back = pace.stopped().then(|| {
                let looked = Instant::now();
                let again = |k: usize, buf: &mut NameBuffer| looked.elapsed() < CALL_DEADLINE && { row(k, buf); true };
                remote::stat_pass_paced(0, jobs.len(), SLOW_PASS_MS, true, None, again);
                statx::answers(&reader.mount) && looked.elapsed() < CALL_DEADLINE
            });
            rows.0
        });
        if read.is_err() {
            went_without(&mount, folder);
        } else if asked.elapsed() > FIRST_WAIT {
            known(&mut servers(), &mount).late = Some(Instant::now());
        }
        read.ok()
    };
    std::thread::scope(|scope| {
        let ask = &ask;
        let asked: Vec<_> = asks
            .into_iter()
            .map(|(mount, (ats, jobs))| (ats, scope.spawn(move || ask(mount, jobs))))
            .collect();
        for (ats, asked) in asked {
            let values = asked.join().ok().flatten().into_iter().flatten();
            ats.into_iter().zip(values).for_each(|(at, value)| out[at] = Some(value));
        }
    });
    out
}

// An idle automount asks its server on the first look inside. The one of the kernel in /proc is on every machine.
fn is_server(mount: &MountRef<'_>) -> bool {
    mount.is_network() || mount.is_autofs() && !mount.mount().starts_with("/proc")
}

fn network(table: &MountTable) -> impl Iterator<Item = &Path> {
    table.mounts().filter(is_server).map(|mount| mount.mount())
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
    folder: Option<&'a Path>,
    // The folder with its links followed, and the server the whole listing is read from, whose reads are bounded already.
    real: OnceLock<(PathBuf, Option<PathBuf>)>,
    away: HashMap<String, PathBuf>,
    // Links met in the pass that lead to a server: their own facts are local, their target is not.
    links: Mutex<HashMap<String, PathBuf>>,
}

impl<'a> Reach<'a> {
    fn of(base: &'a Path, l: &Listing, rows: Range<usize>) -> Option<Reach<'a>> {
        Reach::over((base, again(base, l)), base, l, rows)
    }

    // `top` is the folder the listing shows and `base` the one its rows sit in, which an open outline folder makes two.
    pub(super) fn under(top: &'a Path, base: &'a Path, l: &Listing) -> Option<Reach<'a>> {
        Reach::over((top, Some(top)), base, l, 0..l.len())
    }

    fn over(
        (top, folder): (&'a Path, Option<&'a Path>),
        base: &'a Path,
        l: &Listing,
        rows: Range<usize>,
    ) -> Option<Reach<'a>> {
        // A server sits at a folder or behind a link, so plain files in a folder of their own never ask for the mount table.
        let leads = |row| l.is_dir(row) || l.spans[row].is_symlink() || l.name(row).contains('/');
        if !l.gio_meta.is_empty() || rows.is_empty() || !(top != base || rows.clone().any(leads)) {
            return None;
        }
        let table = iomount::mount_table().ok()?;
        network(&table).next()?;
        let mut reach = Reach {
            table,
            top,
            base,
            folder,
            real: OnceLock::new(),
            away: HashMap::new(),
            links: Mutex::default(),
        };
        reach.away = reach.rows(l, rows);
        Some(reach)
    }

    fn rows(&self, l: &Listing, rows: Range<usize>) -> HashMap<String, PathBuf> {
        let every = (self.top != self.base).then(|| self.server(self.real())).flatten();
        let nested = rows.clone().any(|row| l.name(row).contains('/'));
        let leaves: Vec<_> = network(&self.table)
            .filter_map(|mount| Some((mount, mount.file_name()?.exact_text())))
            .collect();
        let walked = l.search_links
            && nested
            && network(&self.table).any(|mount| mount.starts_with(self.real()));
        let mut parents = ByParent::new(Arc::clone(&self.table));
        rows.filter_map(|row| {
            let name = l.name(row);
            let mount = if every.is_some() {
                every.clone()
            } else if !nested {
                let named = |(mount, leaf): &&(&Path, _)| *leaf == name && mount.parent() == Some(self.real());
                leaves.iter().find(named).and_then(|(mount, _)| self.server(mount))
            } else if l.search_links {
                // A search walks real folders only, so the name spells the place.
                walked.then(|| self.server(&self.real().join(text_path(name)))).flatten()
            } else {
                let (mount, _) = parents.classify_nofollow(&self.base.join(text_path(name)));
                self.server(&mount)
            };
            mount.map(|mount| (name.to_string(), mount))
        })
        .collect()
    }

    fn real(&self) -> &Path {
        &self.real.get_or_init(|| {
            let real = |path| self.table.resolve_path(path).into_owned();
            (real(self.base), self.mount(&real(self.top)))
        }).0
    }

    // The network mount holding a resolved path; a pool or a disk behind FUSE is not one.
    fn mount(&self, resolved: &Path) -> Option<PathBuf> {
        let mount = self.table.classify_resolved(resolved).0;
        let served = gvfs_class(&mount).is_some() || self.table.enclosing_raw(&mount).as_ref().is_some_and(is_server);
        served.then(|| mount.into_owned())
    }

    fn server(&self, resolved: &Path) -> Option<PathBuf> {
        let mount = self.mount(resolved)?;
        self.real();
        let own = self.real.get().and_then(|(_, own)| own.as_ref());
        (Some(&mount) != own).then_some(mount)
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
    pub(super) fn fill<T: Default + Send + 'static>(self, l: &Listing, start: usize, out: &mut [T], one: One<T>) {
        let mut away = self.away;
        away.extend(self.links.into_inner().unwrap_or_else(PoisonError::into_inner));
        if away.is_empty() {
            return;
        }
        let (ats, jobs): (Vec<_>, Vec<_>) = (0..out.len())
            .filter_map(|at| {
                let name = l.name(start + at);
                Some((at, (away.get(name)?.clone(), name.to_string())))
            })
            .unzip();
        let one = move |dir: &StatDirectory<'_>, name: &String, buf: &mut NameBuffer| one(dir, name, buf);
        let read = read(self.base, self.folder, l.search_links, jobs, one);
        for (at, value) in ats.into_iter().zip(read) {
            if let Some(value) = value {
                out[at] = value;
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
pub(super) fn pass<T: Default + Send + 'static>(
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
