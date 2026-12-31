// The per-user preference files flea --default touches: where they are, and the one way they are rewritten.
use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

// How a variable is read: production reads the process environment, a test names its own values.
type Get<'a> = &'a dyn Fn(&str) -> Option<std::ffi::OsString>;

fn process_env(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name)
}

// A set but empty XDG variable means unset, the reading xdg-mime and Omarchy's paths.lua both take.
pub fn env_dir(name: &str) -> Option<PathBuf> {
    env_dir_from(&process_env, name)
}

fn env_dir_from(get: Get, name: &str) -> Option<PathBuf> {
    get(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn home() -> Result<PathBuf, String> {
    home_from(&process_env)
}

fn home_from(get: Get) -> Result<PathBuf, String> {
    env_dir_from(get, "HOME").ok_or_else(|| "HOME is not set, so no per-user preference file can be found".to_string())
}

pub fn config_home() -> Result<PathBuf, String> {
    config_home_from(&process_env)
}

fn config_home_from(get: Get) -> Result<PathBuf, String> {
    match env_dir_from(get, "XDG_CONFIG_HOME") {
        Some(p) => Ok(p),
        None => Ok(home_from(get)?.join(".config")),
    }
}

// The one directory D-Bus, xdg-mime and the desktop all read before any system one, which is what
// makes a file written here outrank a packaged one.
pub fn data_home() -> Result<PathBuf, String> {
    data_home_from(&process_env)
}

pub fn state_home() -> Result<PathBuf, String> {
    match env_dir("XDG_STATE_HOME") {
        Some(path) => Ok(path),
        None => Ok(home()?.join(".local/state")),
    }
}

fn data_home_from(get: Get) -> Result<PathBuf, String> {
    match env_dir_from(get, "XDG_DATA_HOME") {
        Some(p) => Ok(p),
        None => Ok(home_from(get)?.join(".local/share")),
    }
}

// The base every cache path joins its leaf onto: XDG_CACHE_HOME when set, else HOME/.cache, else a folder of this user's own under /tmp.
pub fn cache_home() -> PathBuf {
    cache_home_from(&process_env).unwrap_or_else(|| private_temp(Path::new("/tmp")))
}

// A relative path would put the cache in whatever folder Flea was started from, so it counts as unset.
fn cache_home_from(get: Get) -> Option<PathBuf> {
    let absolute = |name| env_dir_from(get, name).filter(|dir| dir.is_absolute());
    absolute("XDG_CACHE_HOME").or_else(|| absolute("HOME").map(|home| home.join(".cache")))
}

// Nothing can be made below a device, so a cache based here only ever misses.
const NO_CACHE: &str = "/dev/null/flea-cache";

// The shared folder is anyone's to write, so only a real folder that is this user's and closed to everyone else is used.
fn private_temp(shared: &Path) -> PathBuf {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    // SAFETY: geteuid takes no arguments, cannot fail and touches no memory.
    let user = unsafe { geteuid() };
    let dir = shared.join(format!("flea-cache-{user}"));
    let _ = fs::DirBuilder::new().mode(0o700).create(&dir);
    let ours = fs::symlink_metadata(&dir)
        .is_ok_and(|meta| meta.is_dir() && meta.uid() == user && meta.mode() & 0o077 == 0);
    if ours { dir } else { PathBuf::from(NO_CACHE) }
}

unsafe extern "C" {
    fn geteuid() -> u32;
}

// The XDG lookup both install proofs read: the data home first, then every data dir, whose own
// default already names /usr/share, where pacman puts a package's files.
fn data_dirs_from(get: Get) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(h) = data_home_from(get) {
        dirs.push(h);
    }
    let system = get("XDG_DATA_DIRS").and_then(|v| v.into_string().ok()).filter(|v| !v.is_empty());
    let system = system.unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    dirs.extend(system.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    dirs
}

// Where an installed package's own file is looked for, and the one ladder both install proofs read:
// flea --default's desktop entry and flea --picker's portal file, which answered differently about
// the same package until they shared this. Sample input: "applications/com.thisisgm.flea.desktop".
pub fn data_file(relative: &str) -> Option<PathBuf> {
    data_file_from(&process_env, relative)
}

fn data_file_from(get: Get, relative: &str) -> Option<PathBuf> {
    data_dirs_from(get).into_iter().map(|d| d.join(relative)).find(|p| p.is_file())
}

// A user's own state or config file, bounded and opened non-blocking, so a fifo or an endless file in its place is an error.
pub fn read_text(path: &Path, limit: u64) -> std::io::Result<String> {
    crate::backend::regfile::read_text(path, limit)
}

// Identity of a validated target file at read time, rechecked before mutating or unlinking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileVersion {
    pub real_path: PathBuf,
    pub dev: u64,
    pub ino: u64,
    pub len: u64,
    pub mtime: i64,
    pub mtime_nsec: i64,
    pub mode: u32,
    pub was_symlink: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionError { Conflict(String), Io(String) }

impl VersionError {
    pub fn is_conflict(&self) -> bool { matches!(self, Self::Conflict(_)) }
    pub fn into_message(self) -> String { match self { Self::Conflict(m) | Self::Io(m) => m } }
}

fn version_from_meta(real_path: PathBuf, meta: &fs::Metadata, was_symlink: bool) -> FileVersion {
    FileVersion {
        real_path,
        dev: meta.dev(),
        ino: meta.ino(),
        len: meta.len(),
        mtime: meta.mtime(),
        mtime_nsec: meta.mtime_nsec(),
        mode: meta.permissions().mode() & 0o7777,
        was_symlink,
    }
}

#[derive(Debug)]
pub enum ReadTextError {
    TooLarge(u64),
    Io(std::io::Error),
}

impl ReadTextError {
    pub fn message(&self) -> String {
        match self {
            Self::TooLarge(limit) => format!("larger than {limit} bytes"),
            Self::Io(e) => crate::error::io_message(e),
        }
    }
}

pub fn read_text_versioned(path: &Path, limit: u64) -> Result<(String, u32, FileVersion), ReadTextError> {
    use std::io::{Error, ErrorKind};
    let lmeta = fs::symlink_metadata(path).map_err(ReadTextError::Io)?;
    let was_symlink = lmeta.file_type().is_symlink();
    if !fs::metadata(path).map_err(ReadTextError::Io)?.is_file() {
        return Err(ReadTextError::Io(Error::new(
            ErrorKind::InvalidInput,
            "not a regular file",
        )));
    }
    let real_path = fs::canonicalize(path).map_err(ReadTextError::Io)?;
    let (file, meta) =
        crate::backend::regfile::open_if_regular_with_meta(path, 0).map_err(ReadTextError::Io)?;
    let mut text = String::new();
    if meta.len() > limit
        || file.take(limit + 1).read_to_string(&mut text).map_err(ReadTextError::Io)? as u64 > limit
    {
        return Err(ReadTextError::TooLarge(limit));
    }
    let real_meta = fs::metadata(&real_path).map_err(ReadTextError::Io)?;
    if real_meta.dev() != meta.dev() || real_meta.ino() != meta.ino() {
        return Err(ReadTextError::Io(Error::other("file was replaced while reading")));
    }
    let ver = version_from_meta(real_path, &meta, was_symlink);
    Ok((text, ver.mode, ver))
}

pub fn shown(path: &Path) -> std::borrow::Cow<'_, str> {
    if let Some(t) = path.to_str() && t.len() <= 256 { return std::borrow::Cow::Borrowed(t); }
    let text = path.display().to_string();
    if text.len() <= 256 { return std::borrow::Cow::Owned(text); }
    let mut end = 253;
    while !text.is_char_boundary(end) { end -= 1; }
    std::borrow::Cow::Owned(format!("{}...", &text[..end]))
}

fn verify_version(path: &Path, expected: &FileVersion) -> Result<(PathBuf, u32), VersionError> {
    let not_found_conflict = |msg: &str, p: &Path, verb: &str, e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::NotFound {
            VersionError::Conflict(msg.to_string())
        } else {
            VersionError::Io(format!("{} could not be {verb} ({:?})", shown(p), e.kind()))
        }
    };
    let lmeta = fs::symlink_metadata(path)
        .map_err(|e| not_found_conflict("file was removed concurrently; left untouched", path, "read", e))?;
    if lmeta.file_type().is_symlink() != expected.was_symlink {
        return Err(VersionError::Conflict("path file type changed concurrently; left untouched".to_string()));
    }
    let real = fs::canonicalize(path)
        .map_err(|e| not_found_conflict("symlink target changed concurrently; left untouched", path, "resolved", e))?;
    if real != expected.real_path {
        return Err(VersionError::Conflict("symlink target changed concurrently; left untouched".to_string()));
    }
    let meta = fs::metadata(&real)
        .map_err(|e| not_found_conflict("file was removed concurrently; left untouched", &real, "read", e))?;
    let current = version_from_meta(real.clone(), &meta, expected.was_symlink);
    if !meta.is_file() || current != *expected {
        return Err(VersionError::Conflict("file was replaced or modified concurrently; left untouched".to_string()));
    }
    Ok((real, current.mode))
}

// The write AGENTS.md "Predictable path writes" describes: exclusive temp file at the original's own mode, then a rename.
pub fn replace_file(path: &Path, text: &str) -> Result<(), String> {
    // Through the symlink a dotfiles manager may have put here, so the link survives and its target is what changes.
    let real = fs::canonicalize(path).map_err(|e| format!("{} could not be resolved ({:?})", shown(path), e.kind()))?;
    let mode = fs::metadata(&real)
        .map_err(|e| format!("{} could not be read ({:?})", shown(&real), e.kind()))?
        .permissions()
        .mode()
        & 0o7777;
    replace_resolved(&real, text, mode, None).map(|_| ()).map_err(VersionError::into_message)
}

/// Symlink-preserving atomic replacement that revalidates the expected target identity
/// before `rename(2)`. Detection of concurrent edits by uncoordinated external editors is
/// best-effort: POSIX provides no atomic compare-and-rename syscall across the final
/// check-to-rename window.
pub fn replace_file_versioned(path: &Path, expected: &FileVersion, text: &str, mode: Option<u32>) -> Result<FileVersion, VersionError> {
    let (real, current_mode) = verify_version(path, expected)?;
    replace_resolved(&real, text, mode.unwrap_or(current_mode) & 0o7777, Some((path, expected)))
}

struct TempGuard(Option<PathBuf>);
impl TempGuard {
    fn as_path(&self) -> &Path { self.0.as_deref().unwrap_or(Path::new("")) }
    fn disarm(&mut self) { self.0 = None; }
}
impl Drop for TempGuard {
    fn drop(&mut self) { if let Some(p) = self.0.take() { let _ = fs::remove_file(p); } }
}

fn sibling_temp(target: &Path, seq: u64) -> PathBuf {
    let mut raw = OsString::from(target.as_os_str());
    raw.push(format!(".{}.{seq}.tmp", std::process::id()));
    PathBuf::from(raw)
}

fn finish_new(file: &mut fs::File, path: &Path, mode: u32, exact_mode: bool, text: &str) -> Result<fs::Metadata, String> {
    if exact_mode {
        file.set_permissions(fs::Permissions::from_mode(mode))
            .map_err(|e| format!("{} mode could not be set ({:?})", shown(path), e.kind()))?;
    }
    file.write_all(text.as_bytes()).map_err(|e| format!("{} could not be written ({:?})", shown(path), e.kind()))?;
    file.metadata().map_err(|e| format!("{} could not be read ({:?})", shown(path), e.kind()))
}

fn create_sibling_temp(target: &Path, mode: u32, exact_mode: bool, text: &str) -> Result<(TempGuard, fs::Metadata), VersionError> {
    for _ in 0..32 {
        let tmp = sibling_temp(target, TEMP_SEQ.fetch_add(1, Ordering::Relaxed));
        match fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(VersionError::Io(format!("{} could not be created ({:?})", shown(&tmp), e.kind()))),
            Ok(mut file) => {
                let guard = TempGuard(Some(tmp));
                let meta = finish_new(&mut file, guard.as_path(), mode, exact_mode, text).map_err(VersionError::Io)?;
                drop(file);
                return Ok((guard, meta));
            }
        }
    }
    Err(VersionError::Io(format!("{} could not allocate a unique temporary file", shown(target))))
}

/// Publishes an absent `path` atomically from an exclusive sibling temporary file via `hard_link`
/// or Linux `RENAME_NOREPLACE`, falling back to exclusive direct creation (`O_CREAT|O_EXCL`, which
/// prevents overwrites without atomic rename) only when neither is supported; returns `Conflict` if `path` exists.
pub fn create_file_versioned(path: &Path, text: &str) -> Result<FileVersion, VersionError> {
    let name = path.file_name().ok_or_else(|| VersionError::Io(format!("{} has no file name", shown(path))))?;
    let parent_dir = match path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(parent) => {
            fs::create_dir_all(parent).map_err(|e| VersionError::Io(format!("{} could not be created ({:?})", shown(parent), e.kind())))?;
            fs::canonicalize(parent).map_err(|e| VersionError::Io(format!("{} could not be resolved ({:?})", shown(parent), e.kind())))?
        }
        None => fs::canonicalize(".").map_err(|e| VersionError::Io(format!("current directory could not be resolved ({:?})", e.kind())))?,
    };
    let real = parent_dir.join(name);
    let (mut guard, meta) = create_sibling_temp(&real, 0o644, false, text)?;
    let conflict = || VersionError::Conflict("file was created concurrently; left untouched".to_string());
    let io_create = |kind| VersionError::Io(format!("{} could not be created ({kind:?})", shown(path)));
    match fs::hard_link(guard.as_path(), &real) {
        Ok(()) => return Ok(version_from_meta(real, &meta, false)),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(conflict()),
        Err(e) if matches!(e.raw_os_error(), Some(libc::EPERM | libc::EOPNOTSUPP | libc::EXDEV | libc::ENOSYS)) => {}
        Err(e) => return Err(io_create(e.kind())),
    }
    match rustix::fs::renameat_with(rustix::fs::CWD, guard.as_path(), rustix::fs::CWD, &real, rustix::fs::RenameFlags::NOREPLACE) {
        Ok(()) => { guard.disarm(); return Ok(version_from_meta(real, &meta, false)); }
        Err(rustix::io::Errno::EXIST) => return Err(conflict()),
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::NOSYS | rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::PERM | rustix::io::Errno::XDEV) => {}
        Err(e) => return Err(io_create(std::io::Error::from(e).kind())),
    }
    drop(guard);
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o644).open(&real)
        .map_err(|e| if e.kind() == ErrorKind::AlreadyExists { conflict() } else { io_create(e.kind()) })?;
    let meta = finish_new(&mut file, path, 0o644, false, text).map_err(|msg| {
        if let Ok(fd_meta) = file.metadata()
            && fs::symlink_metadata(&real).is_ok_and(|m| m.dev() == fd_meta.dev() && m.ino() == fd_meta.ino())
        { let _ = fs::remove_file(&real); }
        VersionError::Io(msg)
    })?;
    Ok(version_from_meta(real, &meta, false))
}

/// Unlinks `path` after revalidating that its identity still matches `expected`.
/// Detection of concurrent edits by uncoordinated external editors is best-effort: POSIX
/// provides no atomic compare-and-unlink syscall across the final check-to-unlink window.
pub fn remove_file_versioned(path: &Path, expected: &FileVersion) -> Result<(), VersionError> {
    verify_version(path, expected)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(VersionError::Io(format!("{} could not be removed ({:?})", shown(path), e.kind()))),
    }
}

fn replace_resolved(real: &Path, text: &str, mode: u32, check: Option<(&Path, &FileVersion)>) -> Result<FileVersion, VersionError> {
    let (mut guard, meta) = create_sibling_temp(real, mode, true, text)?;
    if let Some((p, v)) = check { verify_version(p, v)?; }
    fs::rename(guard.as_path(), real)
        .map_err(|e| VersionError::Io(format!("{} could not replace {} ({:?})", shown(guard.as_path()), shown(real), e.kind())))?;
    guard.disarm();
    Ok(version_from_meta(real.to_path_buf(), &meta, check.is_some_and(|(_, v)| v.was_symlink)))
}

// The most dashes that split independently: 2^8 readings is 256 probes, where one more dash each doubles them.
const DESKTOP_SPLIT_DASHES: usize = 8;

// Every dash to slash reading of a desktop id under applications/, verbatim first.
pub fn desktop_spellings(id: &str) -> Vec<String> {
    if id.matches('-').count() > DESKTOP_SPLIT_DASHES {
        return vec![
            format!("applications/{}", id),
            format!("applications/{}", id.replace('-', "/")),
        ];
    }
    let mut forms = vec![id.to_string()];
    for (at, _) in id.match_indices('-') {
        let n = forms.len();
        for i in 0..n {
            // Both spellings are one byte, so an earlier split never moves a later dash.
            let mut split = forms[i].clone();
            split.replace_range(at..at + 1, "/");
            forms.push(split);
        }
    }
    forms
        .into_iter()
        .map(|form| format!("applications/{}", form))
        .collect()
}

// A file this process is creating for the first time: O_EXCL, so a symlink planted at the path is
// refused rather than followed, and an existing file is a failure and not a silent overwrite.
pub fn create_file(path: &Path, text: &str) -> Result<(), String> {
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o644).open(path)
        .map_err(|e| format!("{} could not be created ({:?})", shown(path), e.kind()))?;
    finish_new(&mut file, path, 0o644, false, text).map(|_| ())
}

#[cfg(test)]
#[path = "userfile_tests.rs"]
mod tests;
