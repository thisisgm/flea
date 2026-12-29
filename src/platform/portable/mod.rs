//! Portable POSIX fallback delegate for Unix systems without a dedicated kernel adapter.
use crate::native::platform::{
    App, Bitmap, Clipboard, DesktopShell, DirEntry, DirEnum, DirWatch, EntryKind, FileOps,
    HostProc, OsMeta, PathFs, Progress, Thumbs, TrashBin, TrashItem,
};
use std::ffi::{CString, OsStr};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[path = "poll_watch.rs"]
mod poll_watch;
#[path = "unix_helpers.rs"]
mod unix_helpers;

pub struct Portable;

const OPENER: &str = if cfg!(target_os = "macos") {
    "open"
} else {
    "xdg-open"
};

impl OsMeta for Portable {
    const LABEL: &'static str = "portable";
    const CASE_INSENSITIVE: bool = cfg!(target_os = "macos");
    const RELEASE: &'static str = "mac-latest";
    const FILE_MANAGER: &'static str = if cfg!(target_os = "macos") {
        "Finder"
    } else {
        "file manager"
    };
}

impl PathFs for Portable {
    fn to_native(wire: &str) -> Option<PathBuf> {
        unix_helpers::unix_to_native(wire)
    }

    fn to_wire(path: &Path) -> String {
        unix_helpers::unix_to_wire(path)
    }

    fn valid_leaf(name: &str) -> bool {
        unix_helpers::unix_valid_leaf(name)
    }

    fn volumes() -> Vec<String> {
        vec!["/".into()]
    }

    fn free_bytes(dir: &Path) -> u64 {
        let Ok(path) = CString::new(dir.as_os_str().as_bytes()) else {
            return 0;
        };
        let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(path.as_ptr(), &mut stats) } != 0 {
            return 0;
        }
        #[allow(clippy::unnecessary_cast)]
        let (blocks, size) = (stats.f_bavail as u64, stats.f_frsize as u64);
        blocks.saturating_mul(size)
    }

    fn filesystem(_dir: &Path) -> String {
        String::new()
    }

    fn volume_id(path: &Path) -> u64 {
        unix_helpers::unix_volume_id(path)
    }
}

impl DirEnum for Portable {
    type Buffer = ();

    fn read_dir(
        dir: &Path,
        (): &mut (),
        mut visit: impl FnMut(DirEntry<'_>) -> bool,
    ) -> io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Ok(meta) = entry.metadata() else { continue };
            let kind = if meta.is_symlink() {
                Self::kind(&entry.path())?
            } else {
                unix_helpers::plain_kind(&meta)
            };
            let hidden = name.as_bytes().starts_with(b".");
            if !visit(DirEntry {
                name: &name,
                utf8: name.to_str(),
                kind,
                hidden,
                size: meta.len(),
                mtime: meta.mtime(),
            }) {
                break;
            }
        }
        Ok(())
    }

    fn kind(path: &Path) -> io::Result<EntryKind> {
        unix_helpers::unix_kind(path)
    }
}

impl DirWatch for Portable {
    type Watch = poll_watch::PollWatch;

    fn watch(dir: &Path, changed: impl FnMut() + Send + 'static) -> Option<Self::Watch> {
        poll_watch::PollWatch::start(dir, Duration::from_millis(500), changed)
    }
}

impl FileOps for Portable {
    fn copy_file(src: &Path, dst: &Path, progress: Option<Progress<'_>>) -> io::Result<()> {
        unix_helpers::unix_copy_fallback(src, dst, progress)
    }

    fn copy_link(src: &Path, dst: &Path, to_dir: bool) -> io::Result<()> {
        Self::symlink(&std::fs::read_link(src)?, dst, to_dir)
    }

    fn mode(path: &Path) -> io::Result<u32> {
        Ok(path.symlink_metadata()?.permissions().mode() & 0o7777)
    }

    fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }

    fn symlink(target: &Path, link: &Path, _to_dir: bool) -> io::Result<()> {
        std::os::unix::fs::symlink(target, link)
    }

    fn remove_file(path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn remove_dir(path: &Path) -> io::Result<()> {
        unix_helpers::unix_remove_dir(path)
    }
}

impl TrashBin for Portable {
    fn trash(paths: &[PathBuf]) -> io::Result<()> {
        unix_helpers::xdg_trash(paths)
    }

    fn trash_items() -> Vec<TrashItem> {
        unix_helpers::xdg_trash_items()
    }

    fn trash_empty() -> io::Result<()> {
        unix_helpers::xdg_trash_empty()
    }
}

impl DesktopShell for Portable {
    fn open(path: &Path) {
        unix_helpers::start(OPENER, &[path.as_os_str()]);
    }

    fn open_url(url: &str) -> bool {
        unix_helpers::start(OPENER, &[OsStr::new(url)])
    }

    fn apps_for(_path: &Path) -> Vec<App> {
        Vec::new()
    }

    fn open_with(_app: &str, path: &Path) {
        Self::open(path);
    }

    fn reveal(path: &Path) {
        Self::open(path.parent().unwrap_or(path));
    }

    fn terminal(_dir: &Path) {}

    fn default_printer() -> Option<String> {
        None
    }

    fn print(_path: &Path) -> bool {
        false
    }

    fn make_default(_on: bool) -> Result<(), String> {
        Err(unix_helpers::unsupported().to_string())
    }
}

impl Clipboard for Portable {
    fn clip_files() -> Option<(bool, Vec<PathBuf>)> {
        None
    }

    fn set_clip_files(_cut: bool, _paths: &[PathBuf]) -> Result<(), String> {
        Err(unix_helpers::unsupported().to_string())
    }

    fn clear_clip() {}

    fn clip_image() -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

impl Thumbs for Portable {
    type ThumbThread = ();

    fn thumb_thread() {}

    fn thumbnail((): &(), _path: &Path, _edge: u32) -> Option<Bitmap> {
        None
    }
}

impl HostProc for Portable {
    fn quiet(program: impl AsRef<OsStr>) -> Command {
        Command::new(program)
    }

    fn find_program(name: &str) -> Option<PathBuf> {
        unix_helpers::unix_find_program(name)
    }

    fn user_name() -> String {
        unix_helpers::unix_user_name()
    }

    fn is_script(path: &Path) -> bool {
        unix_helpers::unix_is_script(path)
    }

    fn run_script(script: &Path, paths: &[PathBuf]) {
        unix_helpers::unix_run_script(script, paths);
    }
}
