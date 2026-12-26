use super::{
    parse::{self, Hit, Record, Records},
    Ask, Outcome, Snapshot,
};
use crate::backend::{jail, sandbox, sort::name_order};
use flea::bytename::ExactText as _;
use flea::ui_logic_file_search::ContentsMatch;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use std::time::{Duration, Instant};

#[path = "contentsrules.rs"]
pub(super) mod rules;

const RESULT_LIMIT: usize = 64 * 1024 * 1024;
const ERROR_LIMIT: usize = 64 * 1024;
const WALL_LIMIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(5);
// Four rg threads speed up the scan while leaving large hosts CPU headroom for the UI.
const MAX_RG_THREADS: usize = 4;

#[cfg(test)]
#[derive(Default)]
pub(crate) struct Probe {
    pub launcher: std::sync::atomic::AtomicI32,
    pub sandbox: std::sync::Mutex<Option<std::sync::Arc<crate::backend::jail::AtomicSandboxPid>>>,
    pub hold: AtomicBool,
    pub before_spawn: AtomicBool,
    pub reached: AtomicBool,
    pub reaped: AtomicBool,
}

fn nonblocking(fd: i32) -> std::io::Result<()> {
    unsafe extern "C" {
        fn fcntl(fd: i32, command: i32, ...) -> i32;
    }
    const GET_FLAGS: i32 = 3;
    const SET_FLAGS: i32 = 4;
    let flags = unsafe { fcntl(fd, GET_FLAGS) };
    if flags < 0 || unsafe { fcntl(fd, SET_FLAGS, flags | crate::oflags::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// rg's line for a path it could not open or read names the path, then the OS error: "rg: ./Locked: Permission denied (os error 13)".
fn skipped_path(line: &[u8]) -> bool {
    let Some(code) = line
        .strip_prefix(b"rg: ")
        .and_then(|rest| rest.strip_suffix(b")"))
    else {
        return false;
    };
    let Some(at) = code.windows(10).rposition(|part| part == b"(os error ") else {
        return false;
    };
    let digits = &code[at + 10..];
    // A line with no path before its first ": ", as "rg: No space left on device (os error 28)", is rg's own failure.
    let named = code[..at]
        .windows(2)
        .position(|part| part == b": ")
        .is_some_and(|end| end > 0);
    named && !digits.is_empty() && digits.iter().all(u8::is_ascii_digit)
}

/// rg's warning for an ignore file line it cannot parse, prefixed only on the first: "rg: ./.ignore: line 1: error parsing glob 'a{b': ..." then "./.ignore: line 3: ...".
fn ignore_warning(line: &[u8]) -> bool {
    const LINE: &[u8] = b": line ";
    let rest = line.strip_prefix(b"rg: ").unwrap_or(line);
    let Some(at) = rest.windows(LINE.len()).position(|part| part == LINE) else {
        return false;
    };
    let tail = &rest[at + LINE.len()..];
    let digits = tail.iter().take_while(|byte| byte.is_ascii_digit()).count();
    at > 0 && digits > 0 && tail[digits..].starts_with(b": error parsing glob ")
}

fn program() -> Result<PathBuf, String> {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .filter(|path| path.is_absolute())
        .map(|path| path.join("rg"))
        .find(|path| jail::executable_file(path))
        .ok_or_else(|| super::message("search.contents.missing", ""))
}

fn clamp_rg_threads(cpus: usize) -> usize {
    cpus.clamp(1, MAX_RG_THREADS)
}

fn argv(ask: &Ask, tool: &Path) -> Vec<String> {
    let threads = clamp_rg_threads(
        std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1),
    );
    let mut inner = vec![
        tool.exact_text().into_owned(),
        "--no-config".into(),
        "--json".into(),
        "--fixed-strings".into(),
        "--max-count=1".into(),
        "--no-mmap".into(),
        "--no-require-git".into(),
        "--color=never".into(),
        "--encoding=none".into(),
        format!("--threads={threads}"),
    ];
    if ask.hidden {
        inner.push("--hidden".into());
    }
    inner.extend(["--".into(), ask.query.clone(), ".".into()]);
    inner
}

#[cfg(test)]
#[path = "contentsworker_tests.rs"]
mod tests;

pub(super) fn run(
    ask: &Ask,
    stop: &AtomicBool,
    mounts: Arc<crate::backend::mountinfo::MountTable>,
    #[cfg(test)] tool: Option<PathBuf>,
    #[cfg(test)] probe: &Probe,
) -> Outcome {
    let result = execute(
        ask,
        stop,
        mounts,
        #[cfg(test)]
        tool,
        #[cfg(test)]
        probe,
    );
    #[cfg(test)]
    probe.reaped.store(true, Ordering::Release);
    match result {
        Ok(Some(snapshot)) => Outcome::Ready(snapshot),
        Ok(None) => Outcome::Cancelled,
        Err(error) => Outcome::Failed(error),
    }
}

fn execute(
    ask: &Ask,
    stop: &AtomicBool,
    mounts: Arc<crate::backend::mountinfo::MountTable>,
    #[cfg(test)] tool: Option<PathBuf>,
    #[cfg(test)] probe: &Probe,
) -> Result<Option<Snapshot>, String> {
    let started = Instant::now();
    if stop.load(Ordering::Acquire) {
        return Ok(None);
    }
    if let Some(snapshot) = ask.empty_folder_contents() {
        return Ok(Some(snapshot));
    }
    let root = flea::bytename::view(&ask.path);
    let root = &*root;
    let dev = rules::root_dev(root, &mounts)?;
    if stop.load(Ordering::Acquire) { return Ok(None); }
    #[cfg(not(test))]
    let tool = program()?;
    #[cfg(test)]
    let tool = tool.map_or_else(program, Ok)?;
    if !jail::executable_file(&tool) {
        return Err(super::message("search.contents.missing", ""));
    }
    let inner = argv(ask, &tool);
    let mut full = sandbox::wrap_readonly_extra(&inner, &[root, &tool]);
    sandbox::add_status(&mut full, inner.len());
    #[cfg(test)]
    if probe.before_spawn.load(Ordering::Acquire) {
        probe.reached.store(true, Ordering::Release);
        while probe.hold.load(Ordering::Acquire) && !stop.load(Ordering::Acquire) {
            std::thread::sleep(POLL);
        }
    }
    if stop.load(Ordering::Acquire) {
        return Ok(None);
    }
    let mut child = jail::spawn_jailed(&full, |command| {
        command
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    })
    .map_err(|error| error.to_string())?;
    #[cfg(test)]
    {
        probe
            .launcher
            .store(child.child.id() as i32, Ordering::Release);
        *probe.sandbox.lock().unwrap() = Some(child.sandbox_pid.clone());
        if !probe.before_spawn.load(Ordering::Acquire) {
            probe.reached.store(true, Ordering::Release);
            while probe.hold.load(Ordering::Acquire) && !stop.load(Ordering::Acquire) {
                std::thread::sleep(POLL);
            }
        }
    }
    let mut reaped = false;
    let result = collect(&ask.query, &mut child, stop, started, &mut reaped);
    if !reaped {
        jail::kill_tree(&mut child);
    }
    let Some((mut hits, scanned, partial)) = result? else {
        return Ok(None);
    };
    hits.sort_by(|a, b| ranked(&a.path, &b.path));
    let mut matches = Vec::new();
    let mut rules = rules::Directories::with_mounts(root, Arc::clone(&mounts));
    let mut rule_hidden = HashSet::new();
    for hit in hits {
        if stop.load(Ordering::Acquire) {
            return Ok(None);
        }
        if started.elapsed() >= WALL_LIMIT {
            return Err(super::message("search.contents.timeout", ""));
        }
        let relative = Path::new(OsStr::from_bytes(&hit.path));
        let hidden = rules.is_hidden(relative);
        if !ask.hidden && (hidden || relative.ancestors().skip(1).any(|dir| rules.is_hidden(dir))) {
            continue;
        }
        let row = matches.len();
        if hidden {
            rule_hidden.insert(row);
        }
        matches.push(ContentsMatch {
            row,
            path: flea::bytename::path_text(relative).into_owned(),
            path_bytes: hit.path,
            line_no: hit.line_no,
            line: hit.text,
            operable: true,
        });
    }
    if stop.load(Ordering::Acquire) { return Ok(None); }
    Ok(Some(Snapshot {
        ask: ask.clone(),
        matches,
        rule_hidden,
        scanned,
        dev,
        writable: rules::root_writable(root, &mounts)?,
        ms: started.elapsed().as_secs_f64() * 1000.,
        partial,
    }))
}

// CHANGES.md search-ranked: nearest the searched folder first, then by the file's own name, then by its folders.
pub(super) fn ranked(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    fn depth(path: &[u8]) -> usize {
        path.iter().filter(|&&byte| byte == b'/').count()
    }
    fn name(path: &[u8]) -> &[u8] {
        path.rsplit(|&byte| byte == b'/').next().unwrap_or(path)
    }
    depth(a)
        .cmp(&depth(b))
        .then_with(|| name_order(name(a), name(b)))
        .then_with(|| name_order(a, b))
}

fn collect(
    query: &str,
    child: &mut jail::Jailed,
    stop: &AtomicBool,
    started: Instant,
    reaped: &mut bool,
) -> Result<Option<(Vec<Hit>, usize, bool)>, String> {
    let mut stdout = child.child.stdout.take().ok_or("missing ripgrep stdout")?;
    let mut stderr = child.child.stderr.take().ok_or("missing ripgrep stderr")?;
    nonblocking(stdout.as_raw_fd()).map_err(|error| error.to_string())?;
    nonblocking(stderr.as_raw_fd()).map_err(|error| error.to_string())?;
    let mut records = Records::new(query);
    let mut errors = Vec::new();
    // The stderr line still arriving, and whether a finished one named anything but a path rg skipped.
    let mut line = Vec::new();
    let mut foreign = false;
    let mut hits: HashMap<Vec<u8>, Hit> = HashMap::new();
    let mut bytes = 0usize;
    let mut summary = None;
    let mut eof = false;
    let mut err_eof = false;
    loop {
        if stop.load(Ordering::Acquire) {
            return Ok(None);
        }
        if started.elapsed() >= WALL_LIMIT {
            return Err(super::message("search.contents.timeout", ""));
        }
        let mut chunk = [0; 8192];
        let mut progress = false;
        match stdout.read(&mut chunk) {
            Ok(0) => eof = true,
            Ok(n) => {
                progress = true;
                let within = records.feed(&chunk[..n], |line| {
                    match parse::parse(line)? {
                        Record::Hit(hit) => {
                            if !hits.contains_key(&hit.path) {
                                bytes = bytes.saturating_add(hit.path.len() + hit.text.len());
                                hits.insert(hit.path.clone(), hit);
                            }
                        }
                        Record::End { path, binary: true } => {
                            hits.remove(&path);
                        }
                        Record::Summary(searches) => summary = Some(searches),
                        _ => {}
                    }
                    Ok(())
                })?;
                if !within || bytes > RESULT_LIMIT {
                    return Err(super::message("search.contents.limit", ""));
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(error.to_string()),
        }
        match stderr.read(&mut chunk) {
            Ok(0) => err_eof = true,
            Ok(n) => {
                progress = true;
                if errors.len() < ERROR_LIMIT {
                    errors.extend_from_slice(&chunk[..n.min(ERROR_LIMIT - errors.len())]);
                }
                for byte in &chunk[..n] {
                    if *byte == b'\n' {
                        foreign |= !skipped_path(&line) && !ignore_warning(&line);
                        line.clear();
                    } else if line.len() < ERROR_LIMIT {
                        line.push(*byte);
                    }
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(error.to_string()),
        }
        if eof && err_eof
            && let Some(status) = child.child.try_wait().map_err(|error| error.to_string())? {
                *reaped = true;
                foreign |= !line.is_empty() && !skipped_path(&line) && !ignore_warning(&line);
                // Exit 2 after the summary, with only skipped-path or ignore-glob lines, is a finished walk that skipped what it could not read, as the names walk does.
                let skipped = match status.code() {
                    Some(0 | 1) => Some(false),
                    Some(2) if !errors.is_empty() && !foreign => Some(true),
                    _ => None,
                };
                if let (Some(skipped), Some(searches), true) =
                    (skipped, summary, records.is_empty())
                {
                    return Ok(Some((hits.into_values().collect(), searches, skipped)));
                }
                return Err(format!(
                    "ripgrep {status}: {}",
                    String::from_utf8_lossy(&errors).trim()
                ));
            }
        if !progress {
            wait_for_output(&stdout, eof, &stderr, err_eof);
        }
    }
}

// Sleeps until ripgrep writes again, POLL at most: its pipe holds 64 KiB, so a fixed sleep would leave it waiting on a full one.
fn wait_for_output(stdout: &impl AsRawFd, eof: bool, stderr: &impl AsRawFd, err_eof: bool) {
    let waiting = |fd: i32, ended: bool| libc::pollfd {
        fd: if ended { -1 } else { fd },
        events: libc::POLLIN,
        revents: 0,
    };
    let mut fds = [
        waiting(stdout.as_raw_fd(), eof),
        waiting(stderr.as_raw_fd(), err_eof),
    ];
    // SAFETY: fds is two writable pollfds for the whole call, and the pipes outlive it.
    if unsafe { libc::poll(fds.as_mut_ptr(), 2, POLL.as_millis() as i32) } < 0 {
        std::thread::sleep(POLL);
    }
}
