// Repository discovery never starts Git, and the status process sees only read-only mounts.
use super::child::{wait_for_exit, Woke};
use super::gitstatus::budget::Budget;
use super::{jail, regfile, sandbox};
use flea::bytename::ExactText as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

pub const DEADLINE: Duration = Duration::from_secs(5);
const OUTPUT_LIMIT: usize = 32 * 1024 * 1024;
// How long a cancelled or expired status can go unnoticed while Git is quiet.
const CHECK_EVERY: Duration = Duration::from_millis(10);
// Only without a pidfd, where the exit has no event to wait for.
const EXIT_RETRY: Duration = Duration::from_millis(2);
const STDERR_LIMIT: usize = 64 * 1024;
const METADATA_LIMIT_BYTES: usize = 4096;
const READ_CHUNK_BYTES: usize = 8192;
const DRAIN_ALLOCATION_OVERHEAD_BYTES: usize = 128;

#[derive(Debug)]
pub struct Repository {
    pub root: PathBuf,
    pub directory: PathBuf,
    git: PathBuf,
    common: PathBuf,
}

impl Repository {
    // Whether another folder's discovery found this same worktree, so one status answers for both.
    pub fn is_same_worktree(&self, other: &Repository) -> bool {
        self.root == other.root && self.git == other.git && self.common == other.common
    }

    // The folders whose entries Git replaces when the index, HEAD or the current branch move.
    pub fn metadata_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = vec![self.git.clone()];
        let mut keep = |dir: PathBuf| {
            if !dirs.contains(&dir) && dir.is_dir() {
                dirs.push(dir);
            }
        };
        keep(self.common.clone());
        let refs = self.common.join("refs/heads");
        keep(refs.clone());
        keep(self.common.join("reftable"));
        // Sample input: b"ref: refs/heads/feature/login\n" keeps refs/heads/feature, its own folder.
        let branch = small_file(&self.git.join("HEAD")).ok().and_then(|head| {
            let name = head.strip_prefix(b"ref: refs/heads/")?;
            let name = raw_path(name.strip_suffix(b"\n").unwrap_or(name));
            let plain = name
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)));
            plain.then(|| refs.join(name))
        });
        if let Some(parent) = branch.as_deref().and_then(Path::parent) {
            // An unborn branch may need Git to create its ref folder beneath the nearest existing ancestor.
            if let Some(dir) = parent
                .ancestors()
                .take_while(|dir| dir.starts_with(&refs))
                .find(|dir| dir.is_dir())
            {
                keep(dir.to_path_buf());
            }
        }
        dirs
    }
}

pub fn discover(directory: &Path) -> Result<Option<Repository>, String> {
    if !directory.is_absolute() {
        return Err("Git status needs an absolute directory.".into());
    }
    let directory = directory
        .canonicalize()
        .map_err(|error| format!("Git status: {error}"))?;
    if !directory.is_dir() {
        return Err("Git status needs a directory.".into());
    }
    for root in directory.ancestors() {
        let dotgit = root.join(".git");
        let meta = match dotgit.metadata() {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("Git status: {error}")),
        };
        let git = if meta.is_dir() {
            dotgit
        } else if meta.is_file() {
            let bytes = small_file(&dotgit)?;
            // Sample input: b"gitdir: ../.git/worktrees/linked\n".
            let name = bytes
                .strip_prefix(b"gitdir: ")
                .ok_or("Git status found an invalid gitdir file.")?;
            root.join(raw_path(name.strip_suffix(b"\n").unwrap_or(name)))
        } else {
            return Err("Git status found an unsupported .git entry.".into());
        };
        let git = git
            .canonicalize()
            .map_err(|error| format!("Git status: {error}"))?;
        let common_file = git.join("commondir");
        let common = if common_file
            .try_exists()
            .map_err(|error| format!("Git status: {error}"))?
        {
            let bytes = small_file(&common_file)?;
            // Sample input: b"../..\n", relative to the Git metadata directory.
            git.join(raw_path(bytes.strip_suffix(b"\n").unwrap_or(&bytes)))
                .canonicalize()
                .map_err(|error| format!("Git status: {error}"))?
        } else {
            git.clone()
        };
        if [&directory, &git, &common]
            .iter()
            .any(|path| path.to_str().is_none())
        {
            return Err("Git status needs UTF-8 repository directory names.".into());
        }
        return Ok(Some(Repository {
            root: root.to_path_buf(),
            directory: directory.clone(),
            git,
            common,
        }));
    }
    Ok(None)
}

fn raw_path(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(bytes.to_vec()).into()
}

fn small_file(path: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    regfile::open_regular(path)
        .ok_or("Git status could not read repository metadata.")?
        .take((METADATA_LIMIT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Git status: {error}"))?;
    if bytes.len() > METADATA_LIMIT_BYTES {
        return Err("Git status repository metadata is too large.".into());
    }
    Ok(bytes)
}

pub fn argv(repo: &Repository) -> Vec<String> {
    let inner: Vec<String> = [
        "/usr/bin/git",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.untrackedCache=false",
        "-c",
        "status.renames=true",
        "status",
        "--porcelain=v2",
        "-z",
        "--branch",
        "--untracked-files=all",
        "--ignore-submodules=none",
        "--",
    ]
    .map(str::to_string)
    .into();
    let mut full = sandbox::wrap_readonly_extra(&inner, &[&repo.root, &repo.git, &repo.common]);
    let at = full.len() - inner.len();
    full.splice(
        at..at,
        [
            "--chdir".into(),
            repo.root.exact_text().into_owned(),
            "--setenv".into(),
            "GIT_OPTIONAL_LOCKS".into(),
            "0".into(),
            "--setenv".into(),
            "GIT_CONFIG_NOSYSTEM".into(),
            "1".into(),
            "--setenv".into(),
            "GIT_CONFIG_GLOBAL".into(),
            "/dev/null".into(),
            "--setenv".into(),
            "GIT_TERMINAL_PROMPT".into(),
            "0".into(),
        ],
    );
    sandbox::add_status(&mut full, inner.len());
    full
}

#[cfg(test)]
pub fn status(repo: &Repository) -> Result<super::gitstatus::Snapshot, String> {
    status_with(repo, &|| false)
}

pub(super) fn status_with(
    repo: &Repository,
    cancelled: &dyn Fn() -> bool,
) -> Result<super::gitstatus::Snapshot, String> {
    let budget = Budget::new(Instant::now() + DEADLINE, cancelled);
    budget.check()?;
    if !sandbox::available() {
        return Err("Git status sandbox is unavailable.".into());
    }
    let bytes = capture_budget(&argv(repo), &budget)?;
    super::gitstatus::parse_with(&bytes, &budget)
}

type Drained = (Pipe, Result<Vec<u8>, String>);

#[derive(Clone, Copy, PartialEq)]
enum Pipe {
    Out,
    Err,
}

fn drain(reader: impl Read + Send + 'static, limit: usize, pipe: Pipe, tx: Sender<Drained>) {
    std::thread::spawn(move || {
        let _ = tx.send((pipe, read_bounded(reader, limit)));
    });
}

// The buffer doubles as output arrives, so a clean repository costs one chunk and never the whole limit.
fn read_bounded(mut reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut chunk = [0; READ_CHUNK_BYTES];
    loop {
        let remaining = (limit + 1 - bytes.len()).min(chunk.len());
        let count = match reader.read(&mut chunk[..remaining]) {
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("Git status: {error}")),
        };
        if count == 0 {
            return Ok(bytes);
        }
        if bytes.capacity() - bytes.len() < count {
            let grown = (bytes.capacity() * 2).clamp(READ_CHUNK_BYTES, limit + 1);
            bytes
                .try_reserve_exact(grown - bytes.len())
                .map_err(|_| "Git status could not allocate its snapshot.")?;
            if bytes.capacity() > limit + 1 {
                return Err("Git status could not allocate its snapshot.".into());
            }
        }
        bytes.extend_from_slice(&chunk[..count]);
        if bytes.len() > limit {
            return Err("Git status output is too large.".into());
        }
    }
}

#[cfg(test)]
pub(super) fn capture(full: &[String], timeout: Duration) -> Result<Vec<u8>, String> {
    capture_with(full, timeout, &|| false)
}

#[cfg(test)]
pub(super) fn capture_with(
    full: &[String],
    timeout: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    let budget = Budget::new(Instant::now() + timeout, cancelled);
    capture_budget(full, &budget)
}

fn capture_budget(full: &[String], budget: &Budget<'_>) -> Result<Vec<u8>, String> {
    // Reserve both complete drain buffers and allocation overhead before either thread starts.
    budget.claim(OUTPUT_LIMIT + 1 + STDERR_LIMIT + 1 + DRAIN_ALLOCATION_OVERHEAD_BYTES)?;
    let mut child = jail::spawn_jailed(full, |cmd| {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    })
    .map_err(|error| format!("Git status: {error}"))?;
    let (tx, drained) = mpsc::channel();
    drain(
        child.child.stdout.take().unwrap(),
        OUTPUT_LIMIT,
        Pipe::Out,
        tx.clone(),
    );
    drain(
        child.child.stderr.take().unwrap(),
        STDERR_LIMIT,
        Pipe::Err,
        tx,
    );
    let (mut out, mut err) = (None, None);
    let failure = loop {
        if let Err(error) = budget.check() {
            break error;
        }
        // Each wait ends on the event it waits for, or after one step to look at the deadline and cancellation again.
        if out.is_none() || err.is_none() {
            match drained.recv_timeout(CHECK_EVERY) {
                Ok((_, Err(error))) => break error,
                Ok((Pipe::Out, bytes)) => out = Some(bytes),
                Ok((Pipe::Err, bytes)) => err = Some(bytes),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break "Git status lost its output.".into(),
            }
            continue;
        }
        if let Woke::Failed(_) = wait_for_exit(&child.child, Instant::now() + CHECK_EVERY) {
            std::thread::sleep(EXIT_RETRY);
        }
        let status = match child.child.try_wait() {
            Ok(Some(status)) => status,
            Ok(None) => continue,
            Err(error) => break format!("Git status: {error}"),
        };
        if status.success() {
            budget.check()?;
            return out.unwrap_or_else(|| Ok(Vec::new()));
        }
        let message = err.and_then(Result::ok).unwrap_or_default();
        return Err(format!(
            "Git status failed ({status}): {}",
            String::from_utf8_lossy(&message).trim()
        ));
    };
    jail::kill_tree(&mut child);
    let message = err.or_else(|| {
        let mut late = std::iter::from_fn(|| drained.recv_timeout(Duration::from_millis(100)).ok());
        late.find(|(pipe, _)| *pipe == Pipe::Err)
            .map(|(_, bytes)| bytes)
    });
    match message {
        Some(Ok(bytes)) if !bytes.is_empty() => Err(format!(
            "{failure} {}",
            String::from_utf8_lossy(&bytes).trim()
        )),
        _ => Err(failure),
    }
}

#[cfg(test)]
#[path = "gitprobe_budget_tests.rs"]
mod budget_tests;
