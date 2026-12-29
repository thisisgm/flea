//! Native macOS compile-time OS delegate: APFS `clonefile`, `kqueue` 0%-idle directory watch,
//! `dirfd`/`fstatat` enumeration, Darwin `statfs` + `/Volumes`, `~/.Trash`, and `open` shell actions.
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

mod clipboard;
mod enumerate;
mod fileops;
mod trash;
mod volumes;
mod watch;

pub struct MacOs;

impl OsMeta for MacOs {
    const LABEL: &'static str = "macos-native, APFS + kqueue";
    const CASE_INSENSITIVE: bool = true;
    const RELEASE: &'static str = "mac-latest";
    const FILE_MANAGER: &'static str = "Finder";
}

impl PathFs for MacOs {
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
        volumes::volumes()
    }

    fn free_bytes(dir: &Path) -> u64 {
        volumes::free_bytes(dir)
    }

    fn filesystem(dir: &Path) -> String {
        volumes::filesystem(dir)
    }

    fn volume_id(path: &Path) -> u64 {
        portable::unix_volume_id(path)
    }
}

impl DirEnum for MacOs {
    type Buffer = enumerate::Buffer;

    fn read_dir(
        dir: &Path,
        buffer: &mut Self::Buffer,
        visit: impl FnMut(DirEntry<'_>) -> bool,
    ) -> io::Result<()> {
        enumerate::read_dir(dir, buffer, visit)
    }

    fn kind(path: &Path) -> io::Result<EntryKind> {
        portable::unix_kind(path)
    }
}

impl DirWatch for MacOs {
    type Watch = watch::Watch;

    fn watch(dir: &Path, changed: impl FnMut() + Send + 'static) -> Option<Self::Watch> {
        watch::Watch::start(dir, changed)
    }
}

impl FileOps for MacOs {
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

impl TrashBin for MacOs {
    fn trash(paths: &[PathBuf]) -> io::Result<()> {
        trash::send(paths)
    }

    fn trash_items() -> Vec<TrashItem> {
        trash::items()
    }

    fn trash_empty() -> io::Result<()> {
        trash::empty()
    }
}

impl DesktopShell for MacOs {
    fn open(path: &Path) {
        portable::start("open", &[path.as_os_str()]);
    }

    fn open_url(url: &str) -> bool {
        portable::start("open", &[OsStr::new(url)])
    }

    fn apps_for(_path: &Path) -> Vec<App> {
        Vec::new()
    }

    fn open_with(app: &str, path: &Path) {
        if app.is_empty() {
            Self::open(path);
        } else {
            portable::start(
                "open",
                &[OsStr::new("-a"), OsStr::new(app), path.as_os_str()],
            );
        }
    }

    fn reveal(path: &Path) {
        portable::start("open", &[OsStr::new("-R"), path.as_os_str()]);
    }

    fn terminal(dir: &Path) {
        portable::start(
            "open",
            &[OsStr::new("-a"), OsStr::new("Terminal"), dir.as_os_str()],
        );
    }

    fn default_printer() -> Option<String> {
        let out = Command::new("lpstat").arg("-d").output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        text.split_once(':')
            .map(|(_, name)| name.trim().to_string())
            .filter(|name| !name.is_empty())
    }

    fn print(path: &Path) -> bool {
        portable::start("lpr", &[path.as_os_str()])
    }

    fn make_default(_on: bool) -> Result<(), String> {
        Err(portable::unsupported().to_string())
    }
}

impl Clipboard for MacOs {
    fn clip_files() -> Option<(bool, Vec<PathBuf>)> {
        clipboard::files()
    }

    fn set_clip_files(cut: bool, paths: &[PathBuf]) -> Result<(), String> {
        clipboard::set_files(cut, paths)
    }

    fn clear_clip() {
        clipboard::clear();
    }

    fn clip_image() -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

impl Thumbs for MacOs {
    type ThumbThread = ();

    fn thumb_thread() {}

    fn thumbnail((): &(), _path: &Path, _edge: u32) -> Option<Bitmap> {
        None
    }
}

impl HostProc for MacOs {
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
