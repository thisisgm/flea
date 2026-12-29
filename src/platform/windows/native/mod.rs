//! Win32 compile-time OS delegate. Each submodule owns one OS concern and implements its
//! narrow trait directly for `Windows` with zero runtime dispatch overhead.
use crate::native::platform::{
    App, Bitmap, Clipboard, DesktopShell, DirEntry, DirEnum, DirWatch, EntryKind, FileOps,
    HostProc, OsMeta, PathFs, Progress, Thumbs, TrashBin, TrashItem,
};
use std::ffi::OsStr;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

mod apps;
mod clip_image;
mod clipboard;
mod default_handler;
mod enumerate;
mod fileops;
mod paths;
mod recycle;
mod shell;
mod thumbnail;
mod volumes;
mod watch;

use paths::with_long;

pub struct Windows;

/// Runs a console program without its window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

impl OsMeta for Windows {
    const LABEL: &'static str = "windows-native, GPUI + D3D11";
    const CASE_INSENSITIVE: bool = true;
    const RELEASE: &'static str = "win-latest";
    const FILE_MANAGER: &'static str = "Explorer";
}

impl PathFs for Windows {
    fn to_native(wire: &str) -> Option<PathBuf> {
        paths::to_native(wire)
    }

    fn to_wire(path: &Path) -> String {
        paths::to_wire(path)
    }

    fn valid_leaf(name: &str) -> bool {
        paths::valid_leaf(name)
    }

    fn volumes() -> Vec<String> {
        volumes::letters()
            .map(|letter| format!("{letter}:"))
            .collect()
    }

    fn free_bytes(dir: &Path) -> u64 {
        volumes::free_bytes(dir)
    }

    fn filesystem(dir: &Path) -> String {
        volumes::filesystem(dir)
    }

    fn volume_id(path: &Path) -> u64 {
        volumes::id(path)
    }
}

impl DirEnum for Windows {
    type Buffer = enumerate::Buffer;

    fn read_dir(
        dir: &Path,
        buffer: &mut Self::Buffer,
        visit: impl FnMut(DirEntry<'_>) -> bool,
    ) -> io::Result<()> {
        enumerate::read_dir(dir, buffer, visit)
    }

    fn kind(path: &Path) -> io::Result<EntryKind> {
        fileops::kind(path)
    }
}

impl DirWatch for Windows {
    type Watch = watch::Watch;

    fn watch(dir: &Path, changed: impl FnMut() + Send + 'static) -> Option<Self::Watch> {
        watch::Watch::start(dir, changed)
    }
}

impl FileOps for Windows {
    fn copy_file(src: &Path, dst: &Path, progress: Option<Progress<'_>>) -> io::Result<()> {
        fileops::copy(src, dst, 0, progress)
    }

    fn copy_link(src: &Path, dst: &Path, to_dir: bool) -> io::Result<()> {
        fileops::copy_link(src, dst, to_dir)
    }

    fn mode(path: &Path) -> io::Result<u32> {
        let meta = path.symlink_metadata()?;
        Ok(match (meta.is_dir(), meta.permissions().readonly()) {
            (true, false) => 0o755,
            (true, true) => 0o555,
            (false, false) => 0o644,
            (false, true) => 0o444,
        })
    }

    /// Windows has one bit of this: whether the file may be written.
    fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
        let mut permissions = path.metadata()?.permissions();
        permissions.set_readonly(mode & 0o222 == 0);
        std::fs::set_permissions(path, permissions)
    }

    fn symlink(target: &Path, link: &Path, to_dir: bool) -> io::Result<()> {
        if to_dir {
            std::os::windows::fs::symlink_dir(target, link)
        } else {
            std::os::windows::fs::symlink_file(target, link)
        }
    }

    fn remove_file(path: &Path) -> io::Result<()> {
        fileops::remove(path, false)
    }

    fn remove_dir(path: &Path) -> io::Result<()> {
        fileops::remove(path, true)
    }
}

impl TrashBin for Windows {
    fn trash(paths: &[PathBuf]) -> io::Result<()> {
        recycle::send(paths)
    }

    fn trash_items() -> Vec<TrashItem> {
        recycle::items()
    }

    fn trash_empty() -> io::Result<()> {
        recycle::empty()
    }
}

impl DesktopShell for Windows {
    fn open(path: &Path) {
        shell::execute("open", path.as_os_str());
    }

    fn open_url(url: &str) -> bool {
        shell::execute("open", OsStr::new(url))
    }

    fn apps_for(path: &Path) -> Vec<App> {
        apps::for_file(path)
    }

    fn open_with(app: &str, path: &Path) {
        apps::launch(app, path);
    }

    fn reveal(path: &Path) {
        shell::reveal(path);
    }

    fn terminal(dir: &Path) {
        shell::terminal(dir);
    }

    fn default_printer() -> Option<String> {
        shell::default_printer()
    }

    fn print(path: &Path) -> bool {
        shell::execute("print", path.as_os_str())
    }

    fn make_default(on: bool) -> Result<(), String> {
        default_handler::set(on)
    }
}

impl Clipboard for Windows {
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
        clip_image::read_clipboard_png()
    }
}

impl Thumbs for Windows {
    type ThumbThread = thumbnail::Apartment;

    fn thumb_thread() -> Self::ThumbThread {
        thumbnail::Apartment::enter()
    }

    fn thumbnail(thread: &Self::ThumbThread, path: &Path, edge: u32) -> Option<Bitmap> {
        thumbnail::draw(thread, path, edge)
    }
}

impl HostProc for Windows {
    fn quiet(program: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(program);
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }

    /// The system's own copy first, so nothing earlier on PATH stands in for `tar`.
    fn find_program(name: &str) -> Option<PathBuf> {
        let file = format!("{name}.exe");
        let system =
            std::env::var_os("SystemRoot").map(|root| PathBuf::from(root).join("System32"));
        let path = std::env::var_os("PATH").unwrap_or_default();
        system
            .into_iter()
            .chain(std::env::split_paths(&path))
            .map(|dir| dir.join(&file))
            .find(|path| path.is_file())
    }

    fn user_name() -> String {
        std::env::var("USERNAME").unwrap_or_else(|_| "user".into())
    }

    fn is_script(path: &Path) -> bool {
        let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
        ["bat", "cmd", "ps1", "exe"]
            .iter()
            .any(|known| known.eq_ignore_ascii_case(ext))
    }

    fn run_script(script: &Path, paths: &[PathBuf]) {
        let powershell = script
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ps1"));
        let mut command = if powershell {
            let mut command = Self::quiet("powershell.exe");
            command.args(["-NoProfile", "-File"]).arg(script);
            command
        } else {
            Self::quiet(script)
        };
        let _ = command.args(paths).spawn();
    }
}
