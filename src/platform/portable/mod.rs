//! The contract on the standard library and POSIX alone. The core's tests run on it, and a new Unix port
//! starts from it: replace one method at a time with the system's own call. What has no portable form
//! answers as absent, never as done.
use crate::native::platform::{App, Bitmap, DirEntry, EntryKind, Platform, Progress, TrashItem};
use std::ffi::{CString, OsStr};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[path = "poll_watch.rs"]
mod poll_watch;

pub struct Portable;

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "not available on this system yet",
    )
}

fn seconds(at: SystemTime) -> i64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |at| at.as_secs() as i64)
}

/// The trash is `$XDG_DATA_HOME/Trash/files`, with the original path kept in a sidecar.
fn trash_dir() -> io::Result<PathBuf> {
    Ok(crate::userfile::data_home()
        .map_err(io::Error::other)?
        .join("Trash"))
}

fn start(program: &str, args: &[&OsStr]) -> bool {
    Command::new(program).args(args).spawn().is_ok()
}

const OPENER: &str = if cfg!(target_os = "macos") {
    "open"
} else {
    "xdg-open"
};

impl Platform for Portable {
    const LABEL: &'static str = "portable";
    const CASE_INSENSITIVE: bool = cfg!(target_os = "macos");
    const RELEASE: &'static str = "mac-latest";
    const FILE_MANAGER: &'static str = if cfg!(target_os = "macos") {
        "Finder"
    } else {
        "file manager"
    };

    fn to_native(wire: &str) -> Option<PathBuf> {
        (!wire.is_empty()).then(|| crate::bytename::text_path(wire).into_owned())
    }

    fn to_wire(path: &Path) -> String {
        crate::bytename::path_text(path).into_owned()
    }

    fn valid_leaf(name: &str) -> bool {
        !matches!(name, "" | "." | "..") && name.len() <= 255 && !name.contains(['/', '\0'])
    }

    type Buffer = ();

    fn read_dir(
        dir: &Path,
        (): &mut (),
        mut visit: impl FnMut(DirEntry<'_>) -> bool,
    ) -> io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            // Gone between the read and this stat: it is not in the folder any more.
            let Ok(meta) = entry.metadata() else { continue };
            let kind = if meta.is_symlink() {
                Self::kind(&entry.path())?
            } else {
                plain(&meta)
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
        path.ancestors()
            .find_map(|path| path.metadata().ok())
            .map_or(0, |meta| meta.dev())
    }

    type Watch = poll_watch::PollWatch;

    fn watch(dir: &Path, changed: impl FnMut() + Send + 'static) -> Option<Self::Watch> {
        poll_watch::PollWatch::start(dir, Duration::from_millis(500), changed)
    }

    fn kind(path: &Path) -> io::Result<EntryKind> {
        let meta = path.symlink_metadata()?;
        if !meta.is_symlink() {
            return Ok(plain(&meta));
        }
        Ok(if path.is_dir() {
            EntryKind::DirLink
        } else {
            EntryKind::FileLink
        })
    }

    fn copy_file(src: &Path, dst: &Path, progress: Option<Progress<'_>>) -> io::Result<()> {
        if let Some(progress) = progress {
            if !progress(0) {
                return Err(io::ErrorKind::Interrupted.into());
            }
        }
        // Through a neighbour, so a copy that fails leaves what was there before.
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let temp = dst.with_file_name(format!(".flea-copy-{}-{serial}", std::process::id()));
        let copied = std::fs::copy(src, &temp).and_then(|_| {
            let meta = src.metadata()?;
            let times = std::fs::FileTimes::new().set_modified(meta.modified()?);
            // A read-only source makes a copy that cannot be opened to write; its time then stays new.
            if let Ok(file) = std::fs::File::options().write(true).open(&temp) {
                file.set_times(times)?;
            }
            std::fs::rename(&temp, dst)
        });
        copied.inspect_err(|_| {
            let _ = std::fs::remove_file(&temp);
        })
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
        if path.is_symlink() {
            std::fs::remove_file(path)
        } else {
            std::fs::remove_dir(path)
        }
    }

    fn trash(paths: &[PathBuf]) -> io::Result<()> {
        let dir = trash_dir()?;
        let (files, info) = (dir.join("files"), dir.join("info"));
        std::fs::create_dir_all(&files)?;
        std::fs::create_dir_all(&info)?;
        for path in paths {
            let name = path
                .file_name()
                .ok_or_else(unsupported)?
                .to_string_lossy()
                .into_owned();
            let free = (0..).map(|n| {
                if n == 0 {
                    name.clone()
                } else {
                    format!("{name}.{n}")
                }
            });
            let name = free
                .into_iter()
                .find(|name| files.join(name).symlink_metadata().is_err())
                .unwrap_or(name);
            let sidecar = info.join(&name);
            std::fs::write(&sidecar, path.as_os_str().as_bytes())?;
            std::fs::rename(path, files.join(&name)).inspect_err(|_| {
                let _ = std::fs::remove_file(&sidecar);
            })?;
        }
        Ok(())
    }

    fn trash_items() -> Vec<TrashItem> {
        let Ok(dir) = trash_dir() else {
            return Vec::new();
        };
        let entries = std::fs::read_dir(dir.join("info"))
            .into_iter()
            .flatten()
            .flatten();
        entries
            .filter_map(|entry| {
                let info = entry.path();
                let data = dir.join("files").join(entry.file_name());
                let meta = data.symlink_metadata().ok()?;
                Some(TrashItem {
                    original: PathBuf::from(OsStr::from_bytes(&std::fs::read(&info).ok()?)),
                    deleted_unix: seconds(entry.metadata().ok()?.modified().ok()?),
                    size: if meta.is_dir() { 0 } else { meta.len() },
                    directory: meta.is_dir(),
                    info: Some(info),
                    data,
                })
            })
            .collect()
    }

    fn trash_empty() -> io::Result<()> {
        for part in ["files", "info"] {
            let part = trash_dir()?.join(part);
            if part.exists() {
                std::fs::remove_dir_all(part)?;
            }
        }
        Ok(())
    }

    fn open(path: &Path) {
        start(OPENER, &[path.as_os_str()]);
    }

    fn open_url(url: &str) -> bool {
        start(OPENER, &[OsStr::new(url)])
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
        Err(unsupported().to_string())
    }

    fn clip_files() -> Option<(bool, Vec<PathBuf>)> {
        None
    }

    fn set_clip_files(_cut: bool, _paths: &[PathBuf]) -> Result<(), String> {
        Err(unsupported().to_string())
    }

    fn clear_clip() {}

    fn clip_image() -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }

    type ThumbThread = ();

    fn thumb_thread() {}

    fn thumbnail((): &(), _path: &Path, _edge: u32) -> Option<Bitmap> {
        None
    }

    fn quiet(program: impl AsRef<OsStr>) -> Command {
        Command::new(program)
    }

    fn find_program(name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|path| path.is_file())
    }

    fn user_name() -> String {
        std::env::var("USER").unwrap_or_else(|_| "user".into())
    }

    fn is_script(path: &Path) -> bool {
        path.metadata()
            .is_ok_and(|meta| meta.is_file() && meta.mode() & 0o111 != 0)
    }

    fn run_script(script: &Path, paths: &[PathBuf]) {
        let _ = Command::new(script).args(paths).spawn();
    }
}

fn plain(meta: &std::fs::Metadata) -> EntryKind {
    if meta.is_dir() {
        EntryKind::Dir
    } else {
        EntryKind::File
    }
}
