// Bounded tool output and deadlines, shared by CUPS queries and sandboxed image jobs.
use super::{archivework::Work, child, jail, sandbox};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub struct Sources<'a> {
    pub selection: Result<Option<Vec<super::menu_actions::Selected>>, String>,
    pub mime: &'a super::mime::Db,
    pub aliases: &'a super::aliases::Aliases,
}

impl Sources<'_> {
    pub fn kinds(self, paths: &[PathBuf]) -> Result<Vec<super::printconvert::Kind>, String> {
        let selected = self.selection?;
        super::menu_actions::validate_sources(selected.as_deref(), paths)?;
        inputs(paths)?;
        Ok(paths
            .iter()
            .map(|path| {
                super::printconvert::classify(&path.to_string_lossy(), self.mime, self.aliases)
            })
            .collect())
    }
}

pub const TOOL_WAIT: Duration = Duration::from_secs(60);
pub const QUERY_WAIT: Duration = Duration::from_secs(10);
const OUTPUT_CAP: usize = 64 * 1024;
// A large office printer lists more than 64 KiB of options.
pub const OPTIONS_CAP: usize = 1024 * 1024;
const STEP: Duration = Duration::from_millis(20);
const READ_CHUNK_BYTES: usize = 4096;
const DRAIN_WAIT: Duration = Duration::from_secs(1);
const CPU_PROBE_MAX: Duration = Duration::from_millis(250);

#[derive(Debug)]
pub struct Failure { pub message: String, pub lingering: bool }

fn drain(pipe: impl Read + Send + 'static, cap: usize) -> Receiver<Result<Vec<u8>, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut pipe = pipe;
        let mut held = Vec::new();
        let mut buf = [0; READ_CHUNK_BYTES];
        let result = loop {
            match pipe.read(&mut buf) {
                Ok(0) => break Ok(held),
                Ok(n) => {
                    let left = (cap + 1).saturating_sub(held.len());
                    held.extend_from_slice(&buf[..n.min(left)]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => break Err(crate::error::io_message(&e)),
            }
        };
        let _ = tx.send(result);
    });
    rx
}

// A tool the system lacks is named as missing; only a missing bwrap or prlimit is the sandbox's own fault.
// Sample input: ["lpstat", "-e"] with NotFound says "lpstat is not installed".
fn spawn_message(argv: &[String], error: &std::io::Error) -> String {
    let tool = argv.first().map_or("tool", String::as_str);
    let launcher = Path::new(tool).file_name().is_some_and(|name| name == sandbox::PRLIMIT || name == sandbox::BWRAP);
    if error.kind() == std::io::ErrorKind::NotFound && !launcher {
        format!("{tool} is not installed")
    } else {
        format!("{tool}: {}", crate::error::io_message(error))
    }
}

fn stat_cpu_ticks(pid: u32) -> u64 {
    let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return 0;
    };
    let Some((_, after)) = text.rsplit_once(')') else {
        return 0;
    };
    let mut fields = after.split_whitespace();
    let utime = fields.nth(11).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let stime = fields.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let cutime = fields.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let cstime = fields.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    utime.saturating_add(stime).saturating_add(cutime).saturating_add(cstime)
}

fn tree_cpu_ticks(jailed: &jail::Jailed) -> u64 {
    let mut total = stat_cpu_ticks(jailed.child.id());
    if let jail::SandboxPid::Running(pid) = jailed.sandbox_pid.load(Ordering::SeqCst) {
        let root = pid.get() as u32;
        total = total.saturating_add(stat_cpu_ticks(root));
        if let Ok(tasks) = std::fs::read_dir(format!("/proc/{root}/task")) {
            for entry in tasks.flatten() {
                let Ok(children) = std::fs::read_to_string(entry.path().join("children")) else {
                    continue;
                };
                for child_pid in children.split_whitespace().filter_map(|s| s.parse::<u32>().ok()) {
                    total = total.saturating_add(stat_cpu_ticks(child_pid));
                }
            }
        }
    }
    total
}

pub fn run(argv: &[String], cancel: &AtomicBool, wait: Duration) -> Result<String, Failure> {
    run_capped(argv, &|| cancel.load(Ordering::Relaxed), wait, false, OUTPUT_CAP)
}

// Boxed tools carry a finite prlimit CPU cap, so counting silence (no CPU ticks) keeps slow or shared cores from timing out healthy work.
pub(crate) fn run_with(
    argv: &[String],
    stop: &dyn Fn() -> bool,
    wait: Duration,
    extend_on_cpu: bool,
) -> Result<String, Failure> {
    run_capped(argv, stop, wait, extend_on_cpu, OUTPUT_CAP)
}

// cap bounds the tool's output; its messages keep OUTPUT_CAP.
pub(crate) fn run_capped(
    argv: &[String],
    stop: &dyn Fn() -> bool,
    wait: Duration,
    extend_on_cpu: bool,
    cap: usize,
) -> Result<String, Failure> {
    let failure = |message| Failure { message, lingering: false };
    if stop() { return Err(failure("cancelled".into())); }
    let mut jailed = jail::spawn_jailed(argv, |cmd| {
        cmd.env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    }).map_err(|e| failure(spawn_message(argv, &e)))?;
    let stdout = drain(jailed.child.stdout.take().expect("piped stdout"), cap);
    let stderr = drain(jailed.child.stderr.take().expect("piped stderr"), OUTPUT_CAP);
    let probe_step = (wait / 4).clamp(STEP, CPU_PROBE_MAX);
    let mut end = Instant::now() + wait;
    let mut next_probe = Instant::now() + probe_step;
    let mut last_ticks = 0u64;
    let (mut out, mut err, mut exited) = (None, None, false);
    let reason = loop {
        if out.is_none() { out = stdout.try_recv().ok(); }
        if err.is_none() { err = stderr.try_recv().ok(); }
        if stop() { break "cancelled".to_string(); }
        let now = Instant::now();
        if extend_on_cpu && !exited && now >= next_probe {
            next_probe = now + probe_step;
            let ticks = tree_cpu_ticks(&jailed);
            if ticks > last_ticks {
                last_ticks = ticks;
                end = now + wait;
            }
        }
        if now >= end { break format!("the tool took longer than {} seconds", wait.as_secs()); }
        if exited && out.is_some() && err.is_some() { break String::new(); }
        if exited {
            // Both pipes close right after the exit, so wait on them and not on the clock.
            let (pipe, held) = if out.is_none() { (&stdout, &mut out) } else { (&stderr, &mut err) };
            *held = pipe.recv_timeout(end.min(now + STEP).saturating_duration_since(now)).ok();
            continue;
        }
        match child::wait_for_exit(&jailed.child, end.min(now + STEP)) {
            child::Woke::Exited => exited = true,
            child::Woke::Deadline => {},
            child::Woke::Failed(e) => break crate::error::io_message(&e),
        }
    };
    if !reason.is_empty() {
        jail::kill_tree(&mut jailed);
        let out_done = out.is_some() || stdout.recv_timeout(DRAIN_WAIT).is_ok();
        let err_done = err.is_some() || stderr.recv_timeout(DRAIN_WAIT).is_ok();
        return Err(Failure { message: reason, lingering: !out_done || !err_done });
    }
    let status = jailed.child.wait().map_err(|e| failure(crate::error::io_message(&e)))?;
    let out = out.unwrap().map_err(failure)?;
    let err = err.unwrap().map_err(failure)?;
    let said = String::from_utf8_lossy(&err);
    if !status.success() {
        // ImageMagick's failed fallback can end with a PNG write error that hides the missing encoder.
        let diagnostic = said.lines().find(|line| line.contains("no encode delegate for this image format")).unwrap_or(&said);
        return Err(failure(super::archivework::failure_message("conversion or print", &status, diagnostic)));
    }
    if out.len() > cap || err.len() > OUTPUT_CAP { return Err(failure("the tool returned too much output".into())); }
    String::from_utf8(out).map_err(|_| failure("the tool returned invalid text".into()))
}

// How many threads a boxed tool may start; only the HEIC encoder leaves the 30 s jail, and magick around it stays on one thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Threads { ToolDefault, One, HeicEncoder }

impl Threads {
    // Tools that run side by side get one thread each.
    pub(crate) fn beside(workers: usize) -> Self {
        if workers > 1 { Self::One } else { Self::ToolDefault }
    }
}

pub(crate) fn boxed_slot(
    argv: Vec<String>,
    work_dir: &Path,
    stop: &dyn Fn() -> bool,
    threads: Threads,
    lingering: &AtomicBool,
) -> Result<String, String> {
    if !sandbox::available() { return Err(super::archivework::SANDBOX_MISSING.into()); }
    let mut full = match threads {
        Threads::HeicEncoder => sandbox::wrap_convert(&argv, &[], work_dir),
        Threads::ToolDefault | Threads::One => sandbox::wrap_compile(&argv, &[], work_dir),
    };
    if threads != Threads::ToolDefault {
        let at = full.len().saturating_sub(argv.len());
        full.splice(
            at..at,
            ["--setenv", "MAGICK_THREAD_LIMIT", "1", "--setenv", "OMP_NUM_THREADS", "1"]
                .map(String::from),
        );
    }
    sandbox::add_status(&mut full, argv.len());
    run_with(&full, stop, TOOL_WAIT, true).map_err(|failure| {
        if failure.lingering { lingering.store(true, Ordering::Relaxed); }
        failure.message
    })
}

pub fn boxed(argv: Vec<String>, work: &mut Work, cancel: &AtomicBool) -> Result<String, String> {
    let lingering = AtomicBool::new(false);
    let outcome = boxed_slot(argv, &work.dir, &|| cancel.load(Ordering::Relaxed), Threads::ToolDefault, &lingering);
    if lingering.load(Ordering::Relaxed) { work.keep(); }
    outcome
}

// Copies have fixed, ordinary names: ImageMagick cannot interpret a source's brackets or coder prefix.
pub fn stage(source: &Path, dest: &Path) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut input = super::regfile::open_if_regular(source, 0).map_err(|e| crate::error::io_message(&e))?;
    let mut output = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(dest)
        .map_err(|e| crate::error::io_message(&e))?;
    std::io::copy(&mut input, &mut output).map_err(|e| crate::error::io_message(&e))?;
    Ok(())
}

pub fn publish(staged: &Path, dest: &Path, cancel: &AtomicBool) -> Result<(), String> {
    let meta = staged.symlink_metadata().map_err(|_| "the converter wrote nothing".to_string())?;
    if !meta.is_file() || meta.len() == 0 { return Err("the converter wrote no regular output file".into()); }
    // Issue 370: a stage workhome kept off a copy-fallback mount lands by the exclusive copy, which the job's cancel stops.
    super::renamecompat::rename_cancellable(staged, dest, cancel).map_err(|e| e.msg)
}

pub fn inputs(paths: &[PathBuf]) -> Result<(), String> {
    use super::printconvert::{MIN_ITEMS, MAX_ITEMS};
    if !(MIN_ITEMS..=MAX_ITEMS).contains(&paths.len()) { return Err(format!("Select between {MIN_ITEMS} and {MAX_ITEMS} items.")); }
    let mut seen = std::collections::HashSet::new();
    for path in paths {
        if !path.is_absolute() || path.file_name().is_none() || path.components().any(|c| c == std::path::Component::ParentDir) {
            return Err("Absolute file paths are required.".into());
        }
        if !seen.insert(path) { return Err("An item was selected more than once.".into()); }
        super::regfile::open_if_regular(path, 0).map_err(|e| format!("{}: {}", path.display(), crate::error::io_message(&e)))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "printtool_tests.rs"]
mod tests;
