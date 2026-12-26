// A test server over a real folder: it refuses what a mount refuses and notes each step with the thread that made it.
use crate::backend::iomount;
use crate::backend::renamecompat::{EINVAL, EPERM};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, Journal, Step};
use flea::bytename::ExactText as _;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

thread_local! {
    static SERVER: RefCell<Option<Arc<Server>>> = const { RefCell::new(None) };
    static NO_THREADS: Cell<bool> = const { Cell::new(false) };
}

// Each step takes this long, so a second one that may run beside it is seen there.
const ANSWER: Duration = Duration::from_millis(3);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Flag,
    Link,
    Probe,
    ProbeCreate,
    Plain,
}

// How many steps of one kind run now, and the most that ever did.
#[derive(Default)]
struct Load {
    now: AtomicUsize,
    most: AtomicUsize,
}

impl Load {
    fn enter(&self) {
        let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
    }
}

type LinkHook = Box<dyn Fn(&Path) + Send + Sync>;

pub(crate) struct Server {
    // Every hard link answers this code.
    link: Option<i32>,
    // Each link after the first waits until this many are under way, or 5 seconds.
    gather: usize,
    // sshfs answers EPERM, not EEXIST, when the new name is taken.
    taken_is_eperm: bool,
    // A link to the file of this name answers this code.
    refused: Mutex<Vec<(&'static str, i32)>>,
    // A link to a hidden new name answers EPERM.
    no_hidden: AtomicBool,
    alias: Mutex<Option<(PathBuf, PathBuf)>>,
    refuse_probe_create: AtomicBool,
    // Another client takes this name just before our step for it arrives.
    taken_late: Mutex<Option<PathBuf>>,
    // Runs on the asking thread when a hard link reaches the server.
    at_link: OnceLock<LinkHook>,
    home: ThreadId,
    steps: Mutex<Vec<(Kind, String, bool)>>,
    links: Load,
    captures: Load,
    plains: Load,
}

pub(crate) struct Held(pub(crate) Arc<Server>);

impl Drop for Held {
    fn drop(&mut self) {
        SERVER.set(None);
    }
}

// A server that refuses the no-clobber flag until the guard drops.
pub(crate) fn serve(link: Option<i32>, gather: usize, taken_is_eperm: bool) -> Held {
    let server = Arc::new(Server {
        link,
        gather,
        taken_is_eperm,
        refused: Mutex::default(),
        no_hidden: AtomicBool::default(),
        alias: Mutex::default(),
        refuse_probe_create: AtomicBool::default(),
        taken_late: Mutex::default(),
        at_link: OnceLock::new(),
        home: std::thread::current().id(),
        steps: Mutex::default(),
        links: Load::default(),
        captures: Load::default(),
        plains: Load::default(),
    });
    SERVER.set(Some(Arc::clone(&server)));
    Held(server)
}

impl Server {
    pub(crate) fn refuse(&self, name: &'static str, code: i32) {
        self.refused.lock().unwrap().push((name, code));
    }
    pub(crate) fn refuse_hidden(&self) {
        self.no_hidden.store(true, Ordering::Relaxed);
    }
    fn refusal(&self, from: &Path) -> Option<i32> {
        let refused = self.refused.lock().unwrap();
        refused.iter().find(|(name, _)| from.ends_with(name)).map(|(_, code)| *code)
    }
    pub(crate) fn alias(&self, name: PathBuf, canonical: PathBuf) {
        *self.alias.lock().unwrap() = Some((name, canonical));
    }
    pub(crate) fn refuse_probe_create(&self) {
        self.refuse_probe_create.store(true, Ordering::Relaxed);
    }
    pub(crate) fn take_late(&self, name: &Path) {
        *self.taken_late.lock().unwrap() = Some(name.to_path_buf());
    }
    pub(crate) fn at_link(&self, hook: impl Fn(&Path) + Send + Sync + 'static) {
        assert!(self.at_link.set(Box::new(hook)).is_ok());
    }
    pub(in super::super) fn others_step(&self, to: &Path) {
        if self.taken_late.lock().unwrap().take_if(|name| name == to).is_some() {
            std::fs::write(to, "other").unwrap();
        }
    }
    fn note(&self, kind: Kind, to: &Path) {
        let leaf = Path::new(to.file_name().unwrap()).exact_text().into_owned();
        let helper = std::thread::current().id() != self.home;
        self.steps.lock().unwrap().push((kind, leaf, helper));
    }
    pub(crate) fn names(&self, kind: Kind) -> Vec<String> {
        let steps = self.steps.lock().unwrap();
        steps.iter().filter(|step| step.0 == kind).map(|step| step.1.clone()).collect()
    }
    pub(crate) fn count(&self, kind: Kind) -> usize {
        self.names(kind).len()
    }
    // Whether any thread but the one that asked for the batch made a step.
    pub(crate) fn helped(&self) -> bool {
        self.steps.lock().unwrap().iter().any(|step| step.2)
    }
    pub(crate) fn most_captures(&self) -> usize {
        self.captures.most.load(Ordering::SeqCst)
    }

    pub(crate) fn most_links(&self) -> usize {
        self.links.most.load(Ordering::SeqCst)
    }
    pub(crate) fn most_plains(&self) -> usize {
        self.plains.most.load(Ordering::SeqCst)
    }
}

pub(crate) fn current() -> Option<Arc<Server>> {
    SERVER.with_borrow(Clone::clone)
}

// A helper thread works against the server of the thread that started it.
pub(crate) fn enter(server: Option<Arc<Server>>) {
    SERVER.set(server);
}

pub(crate) fn flag(to: &Path) -> io::Result<()> {
    let Some(server) = current() else { return Ok(()) };
    server.note(Kind::Flag, to);
    std::thread::sleep(ANSWER);
    Err(io::Error::from_raw_os_error(EINVAL))
}

// Another spelling of one directory entry, with no second link on disk.
pub(crate) fn source(path: &Path) -> Cow<'_, Path> {
    let alias = current().and_then(|server| {
        let alias = server.alias.lock().unwrap();
        let (name, canonical) = alias.as_ref()?;
        (path == name).then(|| canonical.clone())
    });
    alias.map_or(Cow::Borrowed(path), Cow::Owned)
}

pub(crate) fn probe_create(path: &Path) -> io::Result<()> {
    if let Some(server) = current() {
        server.note(Kind::ProbeCreate, path);
        if server.refuse_probe_create.load(Ordering::Relaxed) {
            return Err(io::Error::from_raw_os_error(libc::EACCES));
        }
    }
    Ok(())
}

pub(crate) fn link(from: &Path, to: &Path) -> io::Result<()> {
    let Some(server) = current() else { return Ok(()) };
    let probe = to.file_name().unwrap().as_encoded_bytes().starts_with(b".flea-link-probe-");
    let first = server.count(Kind::Link) == 0;
    server.note(if probe { Kind::Probe } else { Kind::Link }, to);
    if let Some(hook) = server.at_link.get() {
        hook(to);
    }
    server.links.enter();
    std::thread::sleep(ANSWER);
    let start = Instant::now();
    while !first && server.most_links() < server.gather && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(1));
    }
    server.links.now.fetch_sub(1, Ordering::SeqCst);
    server.others_step(to);
    let hidden = server.no_hidden.load(Ordering::Relaxed) && to.file_name().unwrap().as_encoded_bytes().starts_with(b".");
    let denied = hidden || server.taken_is_eperm && to.symlink_metadata().is_ok();
    let refused = server.refusal(from);
    match server.link.or(refused).or(denied.then_some(EPERM)) {
        Some(code) => Err(io::Error::from_raw_os_error(code)),
        None => Ok(()),
    }
}

pub(crate) struct Capture(Arc<Server>);

impl Drop for Capture {
    fn drop(&mut self) {
        self.0.captures.now.fetch_sub(1, Ordering::SeqCst);
    }
}

// Wait for the other read while holding this one open. The timeout lets a serial implementation return.
pub(crate) fn capture() -> Option<Capture> {
    let server = current()?;
    server.captures.enter();
    let start = Instant::now();
    while server.most_captures() < server.gather && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(1));
    }
    Some(Capture(server))
}

pub(crate) struct Plain(Arc<Server>);

impl Drop for Plain {
    fn drop(&mut self) {
        self.0.plains.now.fetch_sub(1, Ordering::SeqCst);
    }
}

// Held across a plain rename.
pub(crate) fn plain(to: &Path) -> Option<Plain> {
    let server = current()?;
    server.note(Kind::Plain, to);
    server.plains.enter();
    std::thread::sleep(ANSWER);
    server.others_step(to);
    Some(Plain(server))
}

// While set, the system refuses every new thread of this one: no address space holds such a stack.
pub(crate) fn no_threads(refuse: bool) {
    NO_THREADS.set(refuse);
}

pub(crate) fn limit(thread: std::thread::Builder) -> std::thread::Builder {
    if NO_THREADS.get() {
        return thread.stack_size(1 << 60);
    }
    thread
}

pub(crate) fn nfs(d: &TestDir) -> iomount::BodyGuard {
    let at = d.path().display();
    iomount::test_hold_body(format!("1 0 0:99 / {at} rw - nfs4 server:/export rw\n"))
}

pub(crate) fn undo(steps: Vec<Step>) {
    let mut journal = Journal::new();
    journal.push(Entry { op: "bulkrename".into(), steps });
    journal.undo().expect("undo");
}
