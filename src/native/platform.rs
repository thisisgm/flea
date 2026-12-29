//! Compile-time OS delegate traits: each desktop OS fills in narrow, per-concern traits with its
//! fastest native kernel calls. `Os` names one zero-sized type chosen at compile time, so every call
//! is monomorphized and inlined with zero vtables, zero heap overhead, and zero dead OS code.
use std::borrow::Cow;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    /// A link to a file. Never followed by a walk.
    FileLink,
    /// A symlink or junction to a directory. Never followed by a walk.
    DirLink,
}

impl EntryKind {
    pub fn is_dir(self) -> bool {
        matches!(self, Self::Dir | Self::DirLink)
    }
}

/// One directory entry, as the enumeration itself reported it: no per-file stat behind it.
pub struct DirEntry<'a> {
    pub name: &'a OsStr,
    /// Set when the adapter already decoded valid UTF-8, avoiding a second scan per filename.
    pub utf8: Option<&'a str>,
    pub kind: EntryKind,
    pub hidden: bool,
    pub size: u64,
    pub mtime: i64,
}

impl<'a> DirEntry<'a> {
    #[inline]
    pub fn text(&self) -> Cow<'a, str> {
        match self.utf8 {
            Some(text) => Cow::Borrowed(text),
            None => self.name.to_string_lossy(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TrashItem {
    pub original: PathBuf,
    pub data: PathBuf,
    /// A sidecar that describes `data` and goes with it, where the OS keeps one.
    pub info: Option<PathBuf>,
    pub size: u64,
    pub deleted_unix: i64,
    pub directory: bool,
}

pub struct App {
    pub id: String,
    pub label: String,
    pub is_default: bool,
}

/// A drawn thumbnail, straight RGBA.
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Progress of one file: bytes so far. Answering false stops the copy.
pub type Progress<'a> = &'a (dyn Fn(u64) -> bool + Sync);

/// Static identity of the compiled OS delegate.
pub trait OsMeta {
    /// Named by `flea --version`.
    const LABEL: &'static str;
    /// Whether two names that differ only in ASCII case are one file.
    const CASE_INSENSITIVE: bool;
    /// The rolling release `flea --update` follows.
    const RELEASE: &'static str;
    /// What the system calls its own file manager.
    const FILE_MANAGER: &'static str;
}

/// Wire/native path mapping, filename validation, and mounted volume metadata.
pub trait PathFs {
    /// Wire carries `/`-separated text; `None` is the virtual root listing volumes.
    fn to_native(wire: &str) -> Option<PathBuf>;
    fn to_wire(path: &Path) -> String;
    fn valid_leaf(name: &str) -> bool;
    fn volumes() -> Vec<String>;
    fn free_bytes(dir: &Path) -> u64;
    fn filesystem(dir: &Path) -> String;
    fn volume_id(path: &Path) -> u64;
}

/// Batch directory enumeration and non-following entry kind lookup.
pub trait DirEnum {
    /// Reused across directories by one thread (e.g., 64 KiB kernel buffer on Win32).
    type Buffer: Default + Send;
    fn read_dir(
        dir: &Path,
        buffer: &mut Self::Buffer,
        visit: impl FnMut(DirEntry<'_>) -> bool,
    ) -> io::Result<()>;
    /// What `path` itself is, without following symlinks/junctions.
    fn kind(path: &Path) -> io::Result<EntryKind>;
}

/// Event-driven directory change notification (0% idle CPU on kernel-backed delegates).
pub trait DirWatch {
    type Watch: Send;
    fn watch(dir: &Path, changed: impl FnMut() + Send + 'static) -> Option<Self::Watch>;
}

/// Single-file copy/clone, symlinks, permissions, and removal primitives.
pub trait FileOps {
    /// Copies contents, times and attributes, and replaces `dst` (using kernel clone/reflink where available).
    /// `progress` is `None` for small files so kernel-only copies skip per-chunk callback overhead.
    fn copy_file(src: &Path, dst: &Path, progress: Option<Progress<'_>>) -> io::Result<()>;
    fn copy_link(src: &Path, dst: &Path, to_dir: bool) -> io::Result<()>;
    /// Permission bits, or the nearest thing this OS has to them.
    fn mode(path: &Path) -> io::Result<u32>;
    fn set_mode(path: &Path, mode: u32) -> io::Result<()>;
    fn symlink(target: &Path, link: &Path, to_dir: bool) -> io::Result<()>;
    fn remove_file(path: &Path) -> io::Result<()>;
    /// Removes an empty directory, or a directory link without touching what it names.
    fn remove_dir(path: &Path) -> io::Result<()>;
}

/// Native Trash / Recycle Bin operations.
pub trait TrashBin {
    fn trash(paths: &[PathBuf]) -> io::Result<()>;
    fn trash_items() -> Vec<TrashItem>;
    fn trash_empty() -> io::Result<()>;
}

/// Desktop opener, app associations, reveal, terminal, printing, and default handler.
pub trait DesktopShell {
    fn open(path: &Path);
    fn open_url(url: &str) -> bool;
    fn apps_for(path: &Path) -> Vec<App>;
    fn open_with(app: &str, path: &Path);
    fn reveal(path: &Path);
    fn terminal(dir: &Path);
    fn default_printer() -> Option<String>;
    fn print(path: &Path) -> bool;
    fn make_default(on: bool) -> Result<(), String>;
}

/// Native file & image clipboard access.
pub trait Clipboard {
    fn clip_files() -> Option<(bool, Vec<PathBuf>)>;
    fn set_clip_files(cut: bool, paths: &[PathBuf]) -> Result<(), String>;
    fn clear_clip();
    /// PNG bytes, empty when no image is offered.
    fn clip_image() -> Result<Vec<u8>, String>;
}

/// Native thumbnail rendering; `ThumbThread` holds per-worker state (e.g., a Win32 COM apartment).
pub trait Thumbs {
    type ThumbThread;
    fn thumb_thread() -> Self::ThumbThread;
    fn thumbnail(thread: &Self::ThumbThread, path: &Path, edge: u32) -> Option<Bitmap>;
}

/// Host process spawning, PATH lookup, username, and user scripts.
pub trait HostProc {
    /// A command that opens no console window.
    fn quiet(program: impl AsRef<OsStr>) -> Command;
    /// The full path of a tool this OS ships or the user has on PATH.
    fn find_program(name: &str) -> Option<PathBuf>;
    fn user_name() -> String;
    /// Whether a file in the user's scripts folder is one this OS can run.
    fn is_script(path: &Path) -> bool;
    fn run_script(script: &Path, paths: &[PathBuf]);
}

/// Full compile-time OS delegate combining every per-concern trait.
pub trait Platform:
    OsMeta
    + PathFs
    + DirEnum
    + DirWatch
    + FileOps
    + TrashBin
    + DesktopShell
    + Clipboard
    + Thumbs
    + HostProc
{
}

impl<T> Platform for T where
    T: OsMeta
        + PathFs
        + DirEnum
        + DirWatch
        + FileOps
        + TrashBin
        + DesktopShell
        + Clipboard
        + Thumbs
        + HostProc
{
}

#[cfg(target_os = "linux")]
pub use crate::platform_os::Linux as Target;
#[cfg(target_os = "macos")]
pub use crate::platform_os::MacOs as Target;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub use crate::platform_os::Portable as Target;
#[cfg(windows)]
pub use crate::platform_os::Windows as Target;

#[path = "platform_dispatch.rs"]
mod dispatch;
pub use dispatch::{DirWatcher, Os, ReadBuf, ThumbWorker};

/// A path's identity where names fold case, so two spellings of one file compare equal.
pub fn path_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if Os::CASE_INSENSITIVE {
        text.to_ascii_lowercase()
    } else {
        text.into_owned()
    }
}

pub fn same_text(a: &str, b: &str) -> bool {
    if Os::CASE_INSENSITIVE {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Runs `job` over `items` on several threads, for adapters with many small reads to make.
pub fn each<I: Sync>(items: &[I], job: impl Fn(&I) + Sync) {
    super::walk::each(items, || (), |(), item| job(item));
}
