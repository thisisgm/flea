//! Shared POSIX helpers reused by the native Linux, macOS, and Portable delegates.
#![allow(dead_code)]
use crate::native::platform::{EntryKind, Progress, TrashItem};
use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "not available on this system yet",
    )
}

pub(crate) fn seconds(at: SystemTime) -> i64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |at| at.as_secs() as i64)
}

fn xdg_trash_dir() -> io::Result<PathBuf> {
    Ok(crate::userfile::data_home()
        .map_err(io::Error::other)?
        .join("Trash"))
}

pub(crate) fn start(program: &str, args: &[&OsStr]) -> bool {
    Command::new(program).args(args).spawn().is_ok()
}

pub(crate) fn unix_to_native(wire: &str) -> Option<PathBuf> {
    (!wire.is_empty()).then(|| crate::bytename::text_path(wire).into_owned())
}

pub(crate) fn unix_to_wire(path: &Path) -> String {
    crate::bytename::path_text(path).into_owned()
}

pub(crate) fn unix_valid_leaf(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && name.len() <= 255 && !name.contains(['/', '\0'])
}

pub(crate) fn unix_volume_id(path: &Path) -> u64 {
    path.ancestors()
        .find_map(|path| path.metadata().ok())
        .map_or(0, |meta| meta.dev())
}

pub(crate) fn plain_kind(meta: &std::fs::Metadata) -> EntryKind {
    if meta.is_dir() {
        EntryKind::Dir
    } else {
        EntryKind::File
    }
}

pub(crate) fn unix_kind(path: &Path) -> io::Result<EntryKind> {
    let meta = path.symlink_metadata()?;
    if !meta.is_symlink() {
        return Ok(plain_kind(&meta));
    }
    Ok(if path.is_dir() {
        EntryKind::DirLink
    } else {
        EntryKind::FileLink
    })
}

pub(crate) fn unix_copy_fallback(
    src: &Path,
    dst: &Path,
    progress: Option<Progress<'_>>,
) -> io::Result<()> {
    if let Some(progress) = progress
        && !progress(0)
    {
        return Err(io::ErrorKind::Interrupted.into());
    }
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let temp = dst.with_file_name(format!(".flea-copy-{}-{serial}", std::process::id()));
    let copied = std::fs::copy(src, &temp).and_then(|_| {
        let meta = src.metadata()?;
        let times = std::fs::FileTimes::new().set_modified(meta.modified()?);
        if let Ok(file) = std::fs::File::options().write(true).open(&temp) {
            file.set_times(times)?;
        }
        std::fs::rename(&temp, dst)
    });
    copied.inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

pub(crate) fn unix_remove_dir(path: &Path) -> io::Result<()> {
    if path.is_symlink() {
        std::fs::remove_file(path)
    } else {
        std::fs::remove_dir(path)
    }
}

pub(crate) fn xdg_trash(paths: &[PathBuf]) -> io::Result<()> {
    let dir = xdg_trash_dir()?;
    let (files, info) = (dir.join("files"), dir.join("info"));
    std::fs::create_dir_all(&files)?;
    std::fs::create_dir_all(&info)?;
    for path in paths {
        let name = path
            .file_name()
            .ok_or_else(unsupported)?
            .to_string_lossy()
            .into_owned();
        let name = (0..)
            .map(|n| {
                if n == 0 {
                    name.clone()
                } else {
                    format!("{name}.{n}")
                }
            })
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

pub(crate) fn xdg_trash_items() -> Vec<TrashItem> {
    let Ok(dir) = xdg_trash_dir() else {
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

pub(crate) fn xdg_trash_empty() -> io::Result<()> {
    for part in ["files", "info"] {
        let part = xdg_trash_dir()?.join(part);
        if part.exists() {
            std::fs::remove_dir_all(part)?;
        }
    }
    Ok(())
}

pub(crate) fn unix_find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

pub(crate) fn unix_user_name() -> String {
    std::env::var("USER").unwrap_or_else(|_| "user".into())
}

pub(crate) fn unix_is_script(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.mode() & 0o111 != 0)
}

pub(crate) fn unix_run_script(script: &Path, paths: &[PathBuf]) {
    let _ = Command::new(script).args(paths).spawn();
}
