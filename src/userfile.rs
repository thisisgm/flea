// The per-user preference files flea --default touches: where they are, and the one way they are rewritten.
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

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
    pub was_symlink: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionError { Conflict(String), Io(String) }

impl VersionError {
    pub fn is_conflict(&self) -> bool { matches!(self, Self::Conflict(_)) }
    pub fn into_message(self) -> String { match self { Self::Conflict(m) | Self::Io(m) => m } }
}

pub fn read_text_versioned(path: &Path, limit: u64) -> std::io::Result<(String, u32, FileVersion)> {
    use std::io::{Error, ErrorKind};
    let read = || {
        let lmeta = fs::symlink_metadata(path)?;
        let was_symlink = lmeta.file_type().is_symlink();
        if !fs::metadata(path)?.is_file() {
            return Err(Error::new(ErrorKind::InvalidInput, "not a regular file"));
        }
        let real_path = fs::canonicalize(path)?;
        let (file, meta) = crate::backend::regfile::open_if_regular_with_meta(path, 0)?;
        let mut text = String::new();
        if meta.len() > limit || file.take(limit + 1).read_to_string(&mut text)? as u64 > limit {
            return Err(Error::new(ErrorKind::InvalidData, format!("larger than {limit} bytes")));
        }
        let real_meta = fs::metadata(&real_path)?;
        if real_meta.dev() != meta.dev() || real_meta.ino() != meta.ino() {
            return Err(Error::other("file was replaced while reading"));
        }
        let mode = meta.permissions().mode() & 0o7777;
        Ok((text, mode, FileVersion { real_path, dev: meta.dev(), ino: meta.ino(), was_symlink }))
    };
    read().map_err(|e| Error::new(e.kind(), format!("{}: {e}", path.display())))
}

fn verify_version(path: &Path, expected: &FileVersion) -> Result<(PathBuf, u32), VersionError> {
    let lmeta = fs::symlink_metadata(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            VersionError::Conflict("file was removed concurrently; left untouched".to_string())
        } else {
            VersionError::Io(format!("{} could not be read ({:?})", path.display(), e.kind()))
        }
    })?;
    if lmeta.file_type().is_symlink() != expected.was_symlink {
        return Err(VersionError::Conflict("path file type changed concurrently; left untouched".to_string()));
    }
    let real = fs::canonicalize(path)
        .map_err(|e| VersionError::Io(format!("{} could not be resolved ({:?})", path.display(), e.kind())))?;
    if real != expected.real_path {
        return Err(VersionError::Conflict("symlink target changed concurrently; left untouched".to_string()));
    }
    let meta = fs::metadata(&real)
        .map_err(|e| VersionError::Io(format!("{} could not be read ({:?})", real.display(), e.kind())))?;
    if !meta.is_file() || meta.dev() != expected.dev || meta.ino() != expected.ino {
        return Err(VersionError::Conflict("file was replaced concurrently; left untouched".to_string()));
    }
    Ok((real, meta.permissions().mode() & 0o7777))
}

// The write AGENTS.md "Predictable path writes" describes: exclusive temp file at the original's own mode, then a rename.
pub fn replace_file(path: &Path, text: &str) -> Result<(), String> {
    // Through the symlink a dotfiles manager may have put here, so the link survives and its target is what changes.
    let real = fs::canonicalize(path).map_err(|e| format!("{} could not be resolved ({:?})", path.display(), e.kind()))?;
    let mode = fs::metadata(&real)
        .map_err(|e| format!("{} could not be read ({:?})", real.display(), e.kind()))?
        .permissions()
        .mode()
        & 0o7777;
    replace_resolved(&real, text, mode, None).map_err(VersionError::into_message)
}

// Atomic symlink-preserving replacement that revalidates expected target identity before rename.
pub fn replace_file_versioned(path: &Path, expected: &FileVersion, text: &str, mode: Option<u32>) -> Result<(), VersionError> {
    let (real, current_mode) = verify_version(path, expected)?;
    replace_resolved(&real, text, mode.unwrap_or(current_mode) & 0o7777, Some((path, expected)))
}

// Restores target file mode via fchmod only when the opened descriptor still matches `expected`.
pub fn restore_file_mode_versioned(path: &Path, expected: &FileVersion, mode: u32) -> Result<(), VersionError> {
    let (real, _) = verify_version(path, expected)?;
    let (file, meta) = crate::backend::regfile::open_if_regular_with_meta(&real, crate::oflags::O_NOFOLLOW).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound { VersionError::Conflict("file was removed concurrently; left untouched".to_string()) }
        else { VersionError::Io(format!("{} could not be opened ({:?})", real.display(), e.kind())) }
    })?;
    if meta.dev() != expected.dev || meta.ino() != expected.ino {
        return Err(VersionError::Conflict("file was replaced concurrently; left untouched".to_string()));
    }
    let want = mode & 0o7777;
    if (meta.permissions().mode() & 0o7777) != want {
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(want))
            .map_err(|e| VersionError::Io(format!("{} mode could not be restored ({:?})", real.display(), e.kind())))?;
    }
    Ok(())
}

// Removes `path` only if its current identity still matches `expected`.
pub fn remove_file_versioned(path: &Path, expected: &FileVersion) -> Result<(), VersionError> {
    verify_version(path, expected)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(VersionError::Io(format!("{} could not be removed ({:?})", path.display(), e.kind()))),
    }
}

fn replace_resolved(real: &Path, text: &str, mode: u32, check: Option<(&Path, &FileVersion)>) -> Result<(), VersionError> {
    let tmp = PathBuf::from(format!("{}.{}.tmp", real.display(), std::process::id()));
    let _ = fs::remove_file(&tmp);
    let written = write_new(&tmp, mode, true, text)
        .map_err(VersionError::Io)
        .and_then(|()| check.map_or(Ok(()), |(p, v)| verify_version(p, v).map(|_| ())))
        .and_then(|()| {
            fs::rename(&tmp, real)
                .map_err(|e| VersionError::Io(format!("{} could not replace {} ({:?})", tmp.display(), real.display(), e.kind())))
        });
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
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
    write_new(path, 0o644, false, text)
}

fn write_new(tmp: &Path, mode: u32, exact_mode: bool, text: &str) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(tmp)
        .map_err(|e| format!("{} could not be created ({:?})", tmp.display(), e.kind()))?;
    if exact_mode {
        file.set_permissions(fs::Permissions::from_mode(mode))
            .map_err(|e| format!("{} mode could not be set ({:?})", tmp.display(), e.kind()))?;
    }
    file.write_all(text.as_bytes())
        .map_err(|e| format!("{} could not be written ({:?})", tmp.display(), e.kind()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn replace_file_writes_through_a_symlink_and_keeps_the_mode() {
        let d = TestDir::new("replace");
        let real = d.file("real.conf", "old\n");
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).expect("mode");
        let link = d.join("link.conf");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        replace_file(&link, "new\n").expect("replace");
        assert!(fs::symlink_metadata(&link).expect("link").file_type().is_symlink());
        assert_eq!(fs::read_to_string(&real).expect("real"), "new\n");
        assert_eq!(fs::metadata(&real).expect("real").permissions().mode() & 0o777, 0o600);
        // ls -A: the sandbox holds its marker, the file and the link, and no temp file.
        assert_eq!(fs::read_dir(d.path()).expect("dir").count(), 3);
    }

    #[test]
    fn replace_file_leaves_the_original_alone_when_it_cannot_write() {
        let d = TestDir::new("replace-missing");
        assert!(replace_file(&d.join("absent.conf"), "x").is_err());
        assert_eq!(fs::read_dir(d.path()).expect("dir").count(), 1);
    }

    // A getter over named values, so a test reads variables the real environment does not hold.
    fn named(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<std::ffi::OsString> + use<> {
        let owned: Vec<(String, String)> = pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
        move |name| owned.iter().find(|(key, _)| key == name).map(|(_, value)| std::ffi::OsString::from(value))
    }

    #[test]
    fn config_home_reads_a_non_empty_xdg_config_home_and_falls_back_to_home() {
        let set = named(&[("XDG_CONFIG_HOME", "/tmp/flea-test-xdg"), ("HOME", "/flea-test/home")]);
        assert_eq!(config_home_from(&set).expect("set"), PathBuf::from("/tmp/flea-test-xdg"));
        let empty = named(&[("XDG_CONFIG_HOME", ""), ("HOME", "/flea-test/home")]);
        assert_eq!(config_home_from(&empty).expect("fallback"), PathBuf::from("/flea-test/home/.config"));
        assert!(config_home_from(&named(&[])).is_err(), "no HOME and no XDG_CONFIG_HOME names no directory");
    }

    // A directory only one of the two install proofs searched is what put them out of step about one package.
    #[test]
    fn both_install_proofs_read_one_xdg_ladder() {
        let both = named(&[("XDG_DATA_HOME", "/flea-test/data-home"), ("XDG_DATA_DIRS", "/flea-test/only"), ("HOME", "/flea-test/home")]);
        assert_eq!(
            data_dirs_from(&both),
            vec![PathBuf::from("/flea-test/data-home"), PathBuf::from("/flea-test/only")]
        );
        // The first rung is its own function, because the D-Bus claim writes into exactly that one.
        assert_eq!(data_home_from(&both).expect("set"), PathBuf::from("/flea-test/data-home"));
        let no_home = named(&[("XDG_DATA_HOME", ""), ("XDG_DATA_DIRS", "/flea-test/only"), ("HOME", "/flea-test/home")]);
        assert_eq!(data_home_from(&no_home).expect("fallback"), PathBuf::from("/flea-test/home/.local/share"));
        assert_eq!(data_dirs_from(&no_home)[0], PathBuf::from("/flea-test/home/.local/share"));
        // An empty variable is unset, and the default is where pacman puts the package's files.
        let default_dirs = named(&[("XDG_DATA_HOME", "/flea-test/data-home"), ("XDG_DATA_DIRS", "")]);
        assert_eq!(
            data_dirs_from(&default_dirs),
            vec![
                PathBuf::from("/flea-test/data-home"),
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ]
        );

        // The ladder is the half that diverged; this is the join and the find on top of it.
        let d = TestDir::new("data-file");
        let share = d.dir("share/applications");
        fs::write(share.join("flea.test"), "").expect("entry");
        let (absent, dirs) = (d.join("absent").display().to_string(), d.join("share").display().to_string());
        let found = named(&[("XDG_DATA_HOME", &absent), ("XDG_DATA_DIRS", &dirs)]);
        assert_eq!(data_file_from(&found, "applications/flea.test"), Some(share.join("flea.test")));
        assert_eq!(data_file_from(&found, "applications/flea.missing"), None);
    }

    // Loop 5: an empty or relative HOME used to put the cache in the working folder, and no HOME at all in bare /tmp.
    #[test]
    fn the_cache_base_is_absolute_or_a_folder_only_this_user_can_enter() {
        assert_eq!(cache_home_from(&named(&[("XDG_CACHE_HOME", "/flea-test/cache"), ("HOME", "/flea-test/home")])), Some(PathBuf::from("/flea-test/cache")));
        for unset in ["", "relative/cache"] {
            assert_eq!(cache_home_from(&named(&[("XDG_CACHE_HOME", unset), ("HOME", "/flea-test/home")])), Some(PathBuf::from("/flea-test/home/.cache")));
            assert_eq!(cache_home_from(&named(&[("HOME", unset)])), None);
        }
        let d = TestDir::new("cache-private");
        let made = private_temp(d.path());
        assert_eq!(fs::metadata(&made).expect("made").permissions().mode() & 0o777, 0o700);
        assert_eq!(private_temp(d.path()), made, "the same folder serves the next start");
        // What another user could leave under the name first: a folder open to others, or a link to one.
        fs::set_permissions(&made, fs::Permissions::from_mode(0o777)).expect("mode");
        assert_eq!(private_temp(d.path()), PathBuf::from(NO_CACHE));
        let other = d.dir("other");
        fs::set_permissions(&other, fs::Permissions::from_mode(0o700)).expect("mode");
        let planted = d.dir("planted");
        std::os::unix::fs::symlink(&other, planted.join(made.file_name().expect("name"))).expect("symlink");
        assert_eq!(private_temp(&planted), PathBuf::from(NO_CACHE));
    }
}
