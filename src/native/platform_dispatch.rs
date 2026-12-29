//! Zero-cost inherent facade over the compile-time OS delegate `Target`.
//! Callers use `Os::read_dir`, `Os::copy_file`, etc. directly with zero trait-import noise and
//! full LLVM inlining, while generic code can bound on individual narrow traits (`DirEnum`, `FileOps`, ...).
use super::{
    App, Bitmap, Clipboard, DesktopShell, DirEntry, DirEnum, DirWatch, EntryKind, FileOps,
    HostProc, OsMeta, PathFs, Progress, Target, Thumbs, TrashBin, TrashItem,
};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Os;

pub type ReadBuf = <Target as DirEnum>::Buffer;
pub type DirWatcher = <Target as DirWatch>::Watch;
pub type ThumbWorker = <Target as Thumbs>::ThumbThread;

impl Os {
    pub const LABEL: &'static str = Target::LABEL;
    pub const CASE_INSENSITIVE: bool = Target::CASE_INSENSITIVE;
    pub const RELEASE: &'static str = Target::RELEASE;
    pub const FILE_MANAGER: &'static str = Target::FILE_MANAGER;

    #[inline(always)]
    pub fn to_native(wire: &str) -> Option<PathBuf> {
        Target::to_native(wire)
    }
    #[inline(always)]
    pub fn to_wire(path: &Path) -> String {
        Target::to_wire(path)
    }
    #[inline(always)]
    pub fn valid_leaf(name: &str) -> bool {
        Target::valid_leaf(name)
    }
    #[inline(always)]
    pub fn volumes() -> Vec<String> {
        Target::volumes()
    }
    #[inline(always)]
    pub fn free_bytes(dir: &Path) -> u64 {
        Target::free_bytes(dir)
    }
    #[inline(always)]
    pub fn filesystem(dir: &Path) -> String {
        Target::filesystem(dir)
    }
    #[inline(always)]
    pub fn volume_id(path: &Path) -> u64 {
        Target::volume_id(path)
    }
    #[inline(always)]
    pub fn read_dir(
        dir: &Path,
        buffer: &mut ReadBuf,
        visit: impl FnMut(DirEntry<'_>) -> bool,
    ) -> io::Result<()> {
        Target::read_dir(dir, buffer, visit)
    }
    #[inline(always)]
    pub fn kind(path: &Path) -> io::Result<EntryKind> {
        Target::kind(path)
    }
    #[inline(always)]
    pub fn watch(dir: &Path, changed: impl FnMut() + Send + 'static) -> Option<DirWatcher> {
        Target::watch(dir, changed)
    }
    #[inline(always)]
    pub fn copy_file(src: &Path, dst: &Path, progress: Option<Progress<'_>>) -> io::Result<()> {
        Target::copy_file(src, dst, progress)
    }
    #[inline(always)]
    pub fn copy_link(src: &Path, dst: &Path, to_dir: bool) -> io::Result<()> {
        Target::copy_link(src, dst, to_dir)
    }
    #[inline(always)]
    pub fn mode(path: &Path) -> io::Result<u32> {
        Target::mode(path)
    }
    #[inline(always)]
    pub fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
        Target::set_mode(path, mode)
    }
    #[inline(always)]
    pub fn symlink(target: &Path, link: &Path, to_dir: bool) -> io::Result<()> {
        Target::symlink(target, link, to_dir)
    }
    #[inline(always)]
    pub fn remove_file(path: &Path) -> io::Result<()> {
        Target::remove_file(path)
    }
    #[inline(always)]
    pub fn remove_dir(path: &Path) -> io::Result<()> {
        Target::remove_dir(path)
    }
    #[inline(always)]
    pub fn trash(paths: &[PathBuf]) -> io::Result<()> {
        Target::trash(paths)
    }
    #[inline(always)]
    pub fn trash_items() -> Vec<TrashItem> {
        Target::trash_items()
    }
    #[inline(always)]
    pub fn trash_empty() -> io::Result<()> {
        Target::trash_empty()
    }
    #[inline(always)]
    pub fn open(path: &Path) {
        Target::open(path)
    }
    #[inline(always)]
    pub fn open_url(url: &str) -> bool {
        Target::open_url(url)
    }
    #[inline(always)]
    pub fn apps_for(path: &Path) -> Vec<App> {
        Target::apps_for(path)
    }
    #[inline(always)]
    pub fn open_with(app: &str, path: &Path) {
        Target::open_with(app, path)
    }
    #[inline(always)]
    pub fn reveal(path: &Path) {
        Target::reveal(path)
    }
    #[inline(always)]
    pub fn terminal(dir: &Path) {
        Target::terminal(dir)
    }
    #[inline(always)]
    pub fn default_printer() -> Option<String> {
        Target::default_printer()
    }
    #[inline(always)]
    pub fn print(path: &Path) -> bool {
        Target::print(path)
    }
    #[inline(always)]
    pub fn make_default(on: bool) -> Result<(), String> {
        Target::make_default(on)
    }
    #[inline(always)]
    pub fn clip_files() -> Option<(bool, Vec<PathBuf>)> {
        Target::clip_files()
    }
    #[inline(always)]
    pub fn set_clip_files(cut: bool, paths: &[PathBuf]) -> Result<(), String> {
        Target::set_clip_files(cut, paths)
    }
    #[inline(always)]
    pub fn clear_clip() {
        Target::clear_clip()
    }
    #[inline(always)]
    pub fn clip_image() -> Result<Vec<u8>, String> {
        Target::clip_image()
    }
    #[inline(always)]
    pub fn thumb_thread() -> ThumbWorker {
        Target::thumb_thread()
    }
    #[inline(always)]
    pub fn thumbnail(thread: &ThumbWorker, path: &Path, edge: u32) -> Option<Bitmap> {
        Target::thumbnail(thread, path, edge)
    }
    #[inline(always)]
    pub fn quiet(program: impl AsRef<OsStr>) -> Command {
        Target::quiet(program)
    }
    #[inline(always)]
    pub fn find_program(name: &str) -> Option<PathBuf> {
        Target::find_program(name)
    }
    #[inline(always)]
    pub fn user_name() -> String {
        Target::user_name()
    }
    #[inline(always)]
    pub fn is_script(path: &Path) -> bool {
        Target::is_script(path)
    }
    #[inline(always)]
    pub fn run_script(script: &Path, paths: &[PathBuf]) {
        Target::run_script(script, paths)
    }
}
