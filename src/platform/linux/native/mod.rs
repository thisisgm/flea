//! Native Linux compile-time OS delegate: `dirfd`/`fstatat` enumeration, `FICLONE` +
//! `copy_file_range` kernel copy, `inotify` + `eventfd` 0%-idle directory watch, and `statfs`.
use crate::native::platform::{
    App, Bitmap, Clipboard, DesktopShell, DirEntry, DirEnum, DirWatch, EntryKind, FileOps,
    HostProc, OsMeta, PathFs, Progress, Thumbs, TrashBin, TrashItem,
};
use std::ffi::OsStr;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../portable/dirfd_enum.rs"]
mod dirfd_enum;
#[path = "../../portable/unix_helpers.rs"]
mod portable;

mod fileops;
mod watch;

pub struct Linux;

impl OsMeta for Linux {
    const LABEL: &'static str = "linux-native, inotify + copy_file_range";
    const CASE_INSENSITIVE: bool = false;
    const RELEASE: &'static str = "latest";
    const FILE_MANAGER: &'static str = "file manager";
}

impl PathFs for Linux {
    fn to_native(wire: &str) -> Option<PathBuf> {
        portable::unix_to_native(wire)
    }

    fn to_wire(path: &Path) -> String {
        portable::unix_to_wire(path)
    }

    fn valid_leaf(name: &str) -> bool {
        portable::unix_valid_leaf(name)
    }

    fn volumes() -> Vec<String> {
        vec!["/".into()]
    }

    fn free_bytes(dir: &Path) -> u64 {
        crate::fsinfo::read(dir).map_or(0, |info| info.free)
    }

    fn filesystem(dir: &Path) -> String {
        crate::fsinfo::read(dir).map_or_else(String::new, |info| info.name)
    }

    fn volume_id(path: &Path) -> u64 {
        portable::unix_volume_id(path)
    }
}

impl DirEnum for Linux {
    type Buffer = ();

    fn read_dir(
        dir: &Path,
        (): &mut (),
        visit: impl FnMut(DirEntry<'_>) -> bool,
    ) -> io::Result<()> {
        dirfd_enum::read_dir(dir, visit)
    }

    fn kind(path: &Path) -> io::Result<EntryKind> {
        portable::unix_kind(path)
    }
}

impl DirWatch for Linux {
    type Watch = watch::Watch;

    fn watch(dir: &Path, changed: impl FnMut() + Send + 'static) -> Option<Self::Watch> {
        watch::Watch::start(dir, changed)
    }
}

impl FileOps for Linux {
    fn copy_file(src: &Path, dst: &Path, progress: Option<Progress<'_>>) -> io::Result<()> {
        fileops::copy_file(src, dst, progress)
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
        portable::unix_remove_dir(path)
    }
}

impl TrashBin for Linux {
    fn trash(paths: &[PathBuf]) -> io::Result<()> {
        portable::xdg_trash(paths)
    }

    fn trash_items() -> Vec<TrashItem> {
        portable::xdg_trash_items()
    }

    fn trash_empty() -> io::Result<()> {
        portable::xdg_trash_empty()
    }
}

impl DesktopShell for Linux {
    fn open(path: &Path) {
        portable::start("xdg-open", &[path.as_os_str()]);
    }

    fn open_url(url: &str) -> bool {
        portable::start("xdg-open", &[OsStr::new(url)])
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
        Err(portable::unsupported().to_string())
    }
}

impl Clipboard for Linux {
    fn clip_files() -> Option<(bool, Vec<PathBuf>)> {
        None
    }

    fn set_clip_files(_cut: bool, _paths: &[PathBuf]) -> Result<(), String> {
        Err(portable::unsupported().to_string())
    }

    fn clear_clip() {}

    fn clip_image() -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

impl Thumbs for Linux {
    type ThumbThread = ();

    fn thumb_thread() {}

    fn thumbnail((): &(), _path: &Path, _edge: u32) -> Option<Bitmap> {
        None
    }
}

impl HostProc for Linux {
    fn quiet(program: impl AsRef<OsStr>) -> Command {
        Command::new(program)
    }

    fn find_program(name: &str) -> Option<PathBuf> {
        portable::unix_find_program(name)
    }

    fn user_name() -> String {
        portable::unix_user_name()
    }

    fn is_script(path: &Path) -> bool {
        portable::unix_is_script(path)
    }

    fn run_script(script: &Path, paths: &[PathBuf]) {
        portable::unix_run_script(script, paths);
    }
}
