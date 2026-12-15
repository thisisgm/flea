// Inspect state files and replace them with synced, owner-only files.
use super::{MAX_BYTES, OWNER_ONLY_FILE, STATE_NOT_WRITTEN};
use crate::userfile;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

// What a write finds at ui.json: nothing, text to check, or bytes or a file kind no reader here takes.
pub(super) enum Target {
    Missing,
    Text(String),
    Bad,
}

// A link and a directory are refused, never renamed over, as read_write_target refuses them.
pub(super) fn write_target(path: &Path) -> Result<Target, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => Err(format!(
            "{} is a symbolic link, so {STATE_NOT_WRITTEN}",
            path.display()
        )),
        Ok(meta) if meta.is_dir() => Err(format!(
            "{} is not a regular file, so {STATE_NOT_WRITTEN}",
            path.display()
        )),
        Ok(_) => match read_state(path) {
            Ok(text) => Ok(Target::Text(text)),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::InvalidData | std::io::ErrorKind::InvalidInput
                ) =>
            {
                Ok(Target::Bad)
            }
            // Unreadable for permission or I/O is not damage, so nothing is replaced over what may be fine.
            Err(_) => Err(format!(
                "{} could not be read, so {STATE_NOT_WRITTEN}",
                path.display()
            )),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Target::Missing),
        Err(error) => Err(format!(
            "{} could not be inspected ({:?}), so {STATE_NOT_WRITTEN}",
            path.display(),
            error.kind()
        )),
    }
}

// A fifo never blocks the open, a device is never opened, and a file past MAX_BYTES or not UTF-8 is InvalidData.
pub(super) fn read_state(path: &Path) -> std::io::Result<String> {
    userfile::read_text(path, MAX_BYTES)
}

// A link, a device or an unreadable state file is refused, never renamed over; outcome names the document kept.
pub(crate) fn read_write_target(path: &Path, outcome: &str) -> Result<Option<String>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!(
            "{} is a symbolic link, so {outcome}",
            path.display()
        )),
        Ok(meta) if !meta.file_type().is_file() => Err(format!(
            "{} is not a regular file, so {outcome}",
            path.display()
        )),
        // read() answers the shipped defaults for bytes it cannot read, so this rename would put a default document over whatever the operator wrote.
        Ok(_) => fs::read_to_string(path)
            .map(Some)
            .map_err(|_| format!("{} could not be read, so {outcome}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!(
            "{} could not be inspected ({:?}), so {outcome}",
            path.display(),
            error.kind()
        )),
    }
}

// The step runs once the new bytes are synced and before they take the name, so a refused step leaves path as it was.
pub(super) fn replace_after(
    path: &Path,
    text: &str,
    step: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let tmp = PathBuf::from(format!("{}.{}.tmp", path.display(), std::process::id()));
    let _ = fs::remove_file(&tmp);
    let written = write_new(&tmp, text).and_then(|()| step()).and_then(|()| {
        fs::rename(&tmp, path).map_err(|e| {
            format!(
                "{} could not replace {} ({:?})",
                tmp.display(),
                path.display(),
                e.kind()
            )
        })
    });
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    } else {
        sync_parent(path);
    }
    written
}

// Best effort: the rename already holds for readers, and a filesystem that refuses a directory fsync keeps it.
fn sync_parent(path: &Path) {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let _ = fs::File::open(dir).and_then(|dir| dir.sync_all());
}

fn write_new(tmp: &Path, text: &str) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(OWNER_ONLY_FILE)
        .open(tmp)
        .map_err(|e| format!("{} could not be created ({:?})", tmp.display(), e.kind()))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("{} could not be written ({:?})", tmp.display(), e.kind()))
}
