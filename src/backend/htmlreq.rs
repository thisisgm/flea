use flea::bytename::ExactText as _;
use super::{archivework::Work, codereq, htmlcache, htmldeps, jail, opsreq::OpMsg, regfile, sandbox, thumbcache};
use crate::json::{escape, field_bool, field_str, field_usize};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant, SystemTime};

#[path = "htmlqml.rs"]
mod htmlqml;
use htmlqml::{Lookup, PROGRAM};

const MAX_BYTES: u64 = 1_048_576;
const DEFAULT_WIDTH: usize = 984;
const STDERR_CAP: usize = htmldeps::MAX_RECORD_BYTES + STDERR_CHUNK;
const STDERR_CHUNK: usize = 8 * 1024;
const HELPER: &str = include_str!("htmlrender.qml");
const LIMIT: Duration = Duration::from_secs(15);

pub struct Ask {
    token: usize,
    slot: String,
    path: String,
    width: usize,
    height: usize,
    cancel: bool,
}

impl Ask {
    // Sample input: {"c":"html","token":3,"slot":"look","path":"/home/gm/index.html","width":984,"height":625}.
    pub fn parse(line: &str) -> Self {
        let requested_width = field_usize(line, "width").unwrap_or(DEFAULT_WIDTH).max(1);
        let width = requested_width.min(htmlcache::MAX_WIDTH);
        let height = field_usize(line, "height").map(|height| height.max(1).saturating_mul(width).div_ceil(requested_width)
            .clamp(1, htmlcache::MAX_HEIGHT as usize)).unwrap_or(htmlcache::DEFAULT_HEIGHT);
        Self { token: field_usize(line, "token").unwrap_or(0), slot: field_str(line, "slot").unwrap_or_default(),
            path: field_str(line, "path").unwrap_or_default(), width, height,
            cancel: field_bool(line, "cancel") }
    }
}

pub fn spawn(ask: Ask, tx: Sender<OpMsg>) {
    let job = Job::new(ask, tx);
    if job.ask.cancel {
        PROGRAM.cancel(&job);
        let answer = reply(&job.ask, "cancelled", "", 0, "");
        job.finish(Some(answer));
    } else {
        let immediate = PROGRAM.queue_check(job, |worker| {
            // Dropping the closure on spawn failure releases the queue reservation.
            let _ = std::thread::Builder::new().spawn(move || worker.run(htmlcache::root));
        });
        if let Some(job) = immediate {
            job.start(Renderer::Discover);
        }
    }
}

struct Job {
    ask: Ask,
    ticket: codereq::Ticket,
    tx: Sender<OpMsg>,
}

enum Renderer {
    Discover,
    Resolved(Option<PathBuf>),
}

enum CacheCheck {
    Complete(Option<String>),
    Miss(Input),
}

impl Job {
    fn new(ask: Ask, tx: Sender<OpMsg>) -> Self {
        let ticket = codereq::begin(&format!("html:{}", ask.slot));
        Self { ask, ticket, tx }
    }

    fn start(self, renderer: Renderer) {
        if self.ticket.superseded() {
            return;
        }
        // The closure can be dropped on spawn failure, including during probe unwind.
        struct Unstarted(Option<Job>);
        impl Drop for Unstarted {
            fn drop(&mut self) {
                if let Some(job) = self.0.take() {
                    job.finish(None);
                }
            }
        }
        let unstarted = Unstarted(Some(self));
        let _ = std::thread::Builder::new().spawn(move || {
            let mut unstarted = unstarted;
            if let Some(job) = unstarted.0.take() {
                job.run(renderer, htmlcache::root);
            }
        });
    }

    fn run(self, renderer: Renderer, root: impl FnOnce() -> PathBuf) {
        let input = match self.check_cache(root) {
            CacheCheck::Complete(answer) => return self.finish(answer),
            CacheCheck::Miss(input) => input,
        };
        match renderer {
            Renderer::Resolved(qml) => self.render(input, qml.as_deref()),
            Renderer::Discover => match PROGRAM.lookup(self, Instant::now()) {
                Lookup::Ready(job, qml) => job.render(input, qml),
                Lookup::Probe(probe) => {
                    drop(input);
                    let (qml, pending) = probe.run(Instant::now, htmlqml::discover);
                    pending.resume_resolved(qml);
                }
                Lookup::Deferred => {}
            },
        }
    }

    fn check_cache(&self, root: impl FnOnce() -> PathBuf) -> CacheCheck {
        let Some(input) = Input::open(&self.ask, &self.ticket, root) else {
            return CacheCheck::Complete(None);
        };
        if htmlcache::hit(&input.dest, self.ask.width, self.ask.height, input.folder()) {
            return CacheCheck::Complete(input.cached(&self.ask));
        }
        // Check ownership before discovery or rendering. Publish checks it again.
        if self.ticket.superseded() || !htmlcache::replaceable(&input.dest) {
            return CacheCheck::Complete(None);
        }
        CacheCheck::Miss(input)
    }

    fn check_during_probe(self, cache: &htmlqml::ProgramCache, root: impl FnOnce() -> PathBuf) {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.check_cache(root))) {
            Ok(CacheCheck::Complete(answer)) => self.finish(answer),
            Ok(CacheCheck::Miss(input)) => {
                drop(input);
                if let Some(job) = cache.park_miss(self) {
                    job.start(Renderer::Discover);
                }
            }
            Err(_) => self.finish(None),
        }
    }

    fn render(self, input: Input, qml: Option<&Path>) {
        let answer = qml.and_then(|qml| render(&self.ask, &self.ticket, input, qml));
        self.finish(answer);
    }

    fn finish(self, answer: Option<String>) {
        if self.ticket.superseded() {
            return;
        }
        let line = answer.unwrap_or_else(|| reply(&self.ask, "failed", "", 0, ""));
        self.ticket.finish(line, &self.tx);
    }
}

#[derive(Default)]
struct Pending(VecDeque<Job>);

impl Pending {
    fn insert(&mut self, job: Job) {
        if !job.ticket.superseded() {
            self.0.retain(|queued| queued.ask.slot != job.ask.slot);
            self.0.push_back(job);
        }
    }

    fn cancel(&mut self, job: &Job) {
        if !job.ticket.superseded() {
            self.0.retain(|queued| queued.ask.slot != job.ask.slot);
        }
    }

    fn resume(self, qml: Option<&Path>, mut start: impl FnMut(Job, Option<&Path>)) {
        for job in self.0 {
            if !job.ticket.superseded() {
                start(job, qml);
            }
        }
    }

    fn fail(self) {
        self.resume(None, |job, _| job.finish(None));
    }

    fn resume_resolved(self, qml: Option<&Path>) {
        self.resume(qml, |job, qml| {
            job.start(Renderer::Resolved(qml.map(Path::to_path_buf)));
        });
    }
}

// Drain to EOF, retaining only the last bounded line for each helper marker, regardless of console noise.
fn drain_stderr(mut reader: impl Read) -> Vec<u8> {
    let mut markers: [Vec<u8>; 2] = Default::default();
    let mut line = Vec::new();
    let mut chunk = [0; STDERR_CHUNK];
    let mut oversized = false;
    let keep = |line: &[u8], markers: &mut [Vec<u8>; 2]| {
        for (index, marker) in [b"HTML_META ".as_slice(), b"HTML_RESOURCES ".as_slice()].iter().enumerate() {
            if line.windows(marker.len()).any(|part| part == *marker) { markers[index] = line.to_vec() }
        }
    };
    loop {
        let count = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        for &byte in &chunk[..count] {
            if line.len() < STDERR_CAP { line.push(byte) } else { oversized = true }
            if byte != b'\n' { continue }
            if !oversized { keep(&line, &mut markers) }
            line.clear();
            oversized = false;
        }
    }
    if !oversized { keep(&line, &mut markers) }
    markers.concat()
}

fn exclusive(path: &Path, bytes: &[u8]) -> Option<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).ok()?;
    file.write_all(bytes).ok()
}

// The policy is installed before the page parses; runtime files and other URL schemes never become subresources.
fn confined_html(bytes: &[u8]) -> Vec<u8> {
    let policy = b"<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src file://*/page/ data:; style-src 'unsafe-inline' file://*/page/; font-src file://*/page/ data:; media-src file://*/page/; form-action 'none'; base-uri file://*/page/\">";
    let bom = if bytes.starts_with(b"\xef\xbb\xbf") { 3 } else { 0 };
    let mut head = bom;
    loop {
        while bytes.get(head).is_some_and(u8::is_ascii_whitespace) { head += 1; }
        if !bytes[head..].starts_with(b"<!--") { break }
        if bytes[head + 4..].starts_with(b">") { head += 5; continue }
        if bytes[head + 4..].starts_with(b"->") { head += 6; continue }
        let Some(end) = bytes[head + 4..].windows(3).position(|part| part == b"-->") else { break };
        head += 4 + end + 3;
    }
    let doctype = bytes.get(head..head + 9).is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"<!doctype"));
    // WHATWG 13.2.5.58/59/64/65 emits the doctype at the first '>', even inside a quoted identifier.
    let at = if doctype { bytes[head..].iter().position(|b| *b == b'>').map_or(bom, |end| head + end + 1) } else { bom };
    let mut out = Vec::with_capacity(bytes.len() + policy.len());
    out.extend_from_slice(&bytes[..at]);
    out.extend_from_slice(policy);
    out.extend_from_slice(&bytes[at..]);
    out
}

struct Input {
    path: PathBuf,
    file: regfile::RegularFile,
    cache: PathBuf,
    dest: PathBuf,
}

impl Input {
    fn open(ask: &Ask, ticket: &codereq::Ticket, root: impl FnOnce() -> PathBuf) -> Option<Self> {
        let path = flea::bytename::view(&ask.path);
        if ticket.superseded() || !path.is_absolute() || !sandbox::available() {
            return None;
        }
        let path = path.canonicalize().ok()?;
        path.parent()?;
        let (file, meta) = regfile::open_if_regular_with_meta(&path, 0).ok()?;
        if meta.len() > MAX_BYTES {
            return None;
        }
        let cache = root();
        let dest = cache.join(format!(
            "{}.png",
            htmlcache::key(&path, &meta, ask.width, ask.height)
        ));
        Some(Self {
            path,
            file,
            cache,
            dest,
        })
    }

    fn folder(&self) -> &Path {
        self.path.parent().unwrap_or_else(|| Path::new("/"))
    }

    fn cached(self, ask: &Ask) -> Option<String> {
        let (_, total) = read_html(self.file)?;
        Some(reply(ask, "ready", &self.dest.exact_text(), total, ""))
    }
}

fn read_html(file: regfile::RegularFile) -> Option<(Vec<u8>, usize)> {
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES || bytes.contains(&0) {
        return None;
    }
    let total = bytes.iter().filter(|&&b| b == b'\n').count()
        + usize::from(!bytes.is_empty() && !bytes.ends_with(b"\n"));
    Some((bytes, total))
}

fn render(ask: &Ask, ticket: &codereq::Ticket, input: Input, qml: &Path) -> Option<String> {
    if ticket.superseded() {
        return None;
    }
    let Input {
        path,
        file,
        cache,
        dest,
    } = input;
    let folder = path.parent()?;
    let (bytes, total) = read_html(file)?;
    if ticket.superseded() {
        return None;
    }
    std::fs::create_dir_all(&cache).ok()?;
    let work = Work::new(&cache, "html").ok()?;
    exclusive(&work.dir.join("render.qml"), HELPER.as_bytes())?;
    exclusive(&work.dir.join("input.html"), &confined_html(&bytes))?;
    exclusive(&work.dir.join("page.png"), &[])?;
    if ticket.superseded() { return None }
    let url = thumbcache::uri_for(&Path::new("/page").join(path.file_name()?));
    let inner = vec![
        qml.exact_text().into_owned(),
        "/output/render.qml".to_string(),
        "--".to_string(),
        format!("--width={}", ask.width),
        format!("--height={}", ask.height),
        format!("--page={url}"),
        format!("--max-height={}", htmlcache::MAX_HEIGHT),
        format!("--max-resources={}", htmldeps::MAX_RESOURCES),
    ];
    // Taken before the scan, so a file that changes under it never enters the cache's record.
    let started = SystemTime::now();
    let assets = sandbox::page_assets(&bytes, folder);
    let mut argv = sandbox::wrap_html(&inner, &path, &work.dir, &assets);
    sandbox::add_status(&mut argv, inner.len());
    let mut jailed = jail::spawn_jailed(&argv, |cmd| {
        cmd.env_clear().env("PATH", std::env::var_os("PATH").unwrap_or_default());
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        sandbox::lend_assets(cmd, &assets);
    }).ok()?;
    drop(assets);
    let stderr = jailed.child.stderr.take();
    if !ticket.attach(jailed) { return None }
    let reader = std::thread::spawn(move || stderr.map(drain_stderr).unwrap_or_default());
    if !ticket.reap_until(Some(Instant::now() + LIMIT))?.ok()?.success() { return None }
    let png = work.dir.join("page.png");
    if !htmlcache::valid_png(&png, ask.width, ask.height) || ticket.superseded() { return None }
    let log = String::from_utf8_lossy(&reader.join().ok()?).into_owned();
    // Sample input: qml: HTML_META {"title":"Static HTML"}.
    let title = log.lines().find_map(|line| line.split_once("HTML_META ").and_then(|(_, text)| field_str(text, "title"))).unwrap_or_default();
    // Sample input: qml: HTML_RESOURCES {"resources":[{"url":"file:///page/style.css","failed":false}],"overflow":false}.
    let dependencies = log.lines().find_map(|line| line.split_once("HTML_RESOURCES ").and_then(|(_, text)| htmldeps::record(text, folder, started)));
    let record = work.dir.join("page.deps");
    exclusive(&record, dependencies.as_deref().unwrap_or(b"null\n"))?;
    htmlcache::publish(&png, &record, &dest).ok()?;
    htmlcache::evict(&cache);
    Some(reply(ask, "ready", &dest.exact_text(), total, &title))
}

// Sample output: {"t":"html","slot":"look","token":3,"state":"ready","file":"/cache/x.png","total":61,"width":984,"title":"Page"}.
fn reply(ask: &Ask, state: &str, file: &str, total: usize, title: &str) -> String {
    format!(r#"{{"t":"html","slot":"{}","token":{},"state":"{}","file":"{}","total":{},"width":{},"title":"{}"}}"#,
        escape(&ask.slot), ask.token, state, escape(file), total, ask.width, escape(title))
}

#[cfg(test)]
#[path = "htmlreq_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "htmlreq_discovery_tests.rs"]
mod discovery_tests;
